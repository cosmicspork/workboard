// Entry point for `bun run dev` only. It wraps the real Worker with a stand-in
// for Cloudflare Access, so workboard works on localhost: it signs a short-lived
// JWT per request and answers the Worker's request for the team's signing
// keys, so the real verification code runs unchanged. A request that sends
// CF-Access-Client-Id is that service token's; any other is yours.
// wrangler.jsonc does not reference this file; the deployed Worker has no dev
// mode and no way around Access.
import type { Env } from "../src/env";
import worker from "../src/index";

const DEV_TEAM = "dev.invalid";
const RSA = { name: "RSASSA-PKCS1-v1_5", modulusLength: 2048, publicExponent: new Uint8Array([1, 0, 1]), hash: "SHA-256" };

let keys: Promise<CryptoKeyPair> | undefined;
const keyPair = () => (keys ??= crypto.subtle.generateKey(RSA, true, ["sign", "verify"]) as Promise<CryptoKeyPair>);

const b64url = (data: string | ArrayBuffer): string => {
  const bytes = typeof data === "string" ? new TextEncoder().encode(data) : new Uint8Array(data);
  return btoa(String.fromCharCode(...bytes)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
};

async function accessJwt(env: Env, service: string | null): Promise<string> {
  const now = Math.floor(Date.now() / 1000);
  const claims = { iss: `https://${DEV_TEAM}`, aud: [env.ACCESS_AUD], iat: now, exp: now + 60, ...(service ? { common_name: service } : { email: "you@dev.invalid" }) };
  const input = `${b64url(JSON.stringify({ alg: "RS256", kid: "dev", typ: "JWT" }))}.${b64url(JSON.stringify(claims))}`;
  const sig = await crypto.subtle.sign("RSASSA-PKCS1-v1_5", (await keyPair()).privateKey, new TextEncoder().encode(input));
  return `${input}.${b64url(sig)}`;
}

const realFetch = globalThis.fetch;
globalThis.fetch = async (input, init) => {
  const url = input instanceof Request ? input.url : String(input);
  if (url !== `https://${DEV_TEAM}/cdn-cgi/access/certs`) return realFetch(input, init);
  const jwk = (await crypto.subtle.exportKey("jwk", (await keyPair()).publicKey)) as JsonWebKey;
  return Response.json({ keys: [{ ...jwk, kid: "dev", alg: "RS256" }] });
};

export default {
  async fetch(req: Request, env: Env): Promise<Response> {
    if (env.ACCESS_TEAM_DOMAIN !== DEV_TEAM) return new Response("dev entry: start it with `bun run dev`\n", { status: 500 });
    const url = new URL(req.url);
    url.protocol = "https:";
    url.hostname = env.HOST;
    url.port = "";
    const headers = new Headers(req.headers);
    headers.set("Cf-Access-Jwt-Assertion", await accessJwt(env, headers.get("CF-Access-Client-Id")));
    // The browser's origin is localhost; the Worker expects its own.
    if (headers.has("Origin")) headers.set("Origin", url.origin);
    return worker.fetch(new Request(url, { method: req.method, headers, body: req.body, redirect: "manual" }), env);
  },
} satisfies ExportedHandler<Env>;
