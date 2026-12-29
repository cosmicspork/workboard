import { env } from "cloudflare:workers";
import { vi } from "vitest";
import worker from "../src/index";

export const HOST = `https://${env.HOST}`;
const ISSUER = `https://${env.ACCESS_TEAM_DOMAIN}`;
const KID = "test-key";
export const ME = { email: "operator@example.com" };
export const HOME = { common_name: "home.access" };
export const MAC = { common_name: "mac.access" };

// ---- a stand-in for Cloudflare Access ---------------------------------------

let keys: CryptoKeyPair | undefined;
const RSA = { name: "RSASSA-PKCS1-v1_5", modulusLength: 2048, publicExponent: new Uint8Array([1, 0, 1]), hash: "SHA-256" };
const newKeys = async () => (await crypto.subtle.generateKey(RSA, true, ["sign", "verify"])) as CryptoKeyPair;
const keyPair = async () => (keys ??= await newKeys());

export async function installAccess() {
  const jwk = (await crypto.subtle.exportKey("jwk", (await keyPair()).publicKey)) as JsonWebKey;
  return vi.spyOn(globalThis, "fetch").mockImplementation(async (input) => {
    const url = input instanceof Request ? input.url : String(input);
    if (url === `${ISSUER}/cdn-cgi/access/certs`) return Response.json({ keys: [{ ...jwk, kid: KID, alg: "RS256", use: "sig" }] });
    throw new Error(`unexpected outbound fetch: ${url}`);
  });
}

const b64url = (data: ArrayBuffer | string): string => {
  const bytes = typeof data === "string" ? new TextEncoder().encode(data) : new Uint8Array(data);
  return btoa(String.fromCharCode(...bytes)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
};

export async function token(claims: Record<string, unknown>, opts: { header?: Record<string, unknown>; foreignKey?: boolean } = {}): Promise<string> {
  const now = Math.floor(Date.now() / 1000);
  const header = { alg: "RS256", kid: KID, typ: "JWT", ...opts.header };
  const all = { iss: ISSUER, aud: [env.ACCESS_AUD], iat: now, nbf: now, exp: now + 300, ...claims };
  const input = `${b64url(JSON.stringify(header))}.${b64url(JSON.stringify(all))}`;
  const { privateKey } = opts.foreignKey ? await newKeys() : await keyPair();
  return `${input}.${b64url(await crypto.subtle.sign("RSASSA-PKCS1-v1_5", privateKey, new TextEncoder().encode(input)))}`;
}

// ---- calls ------------------------------------------------------------------

export async function send(path: string, init: RequestInit = {}, claims: Record<string, unknown> | null = ME): Promise<Response> {
  const headers = new Headers(init.headers);
  if (claims) headers.set("Cf-Access-Jwt-Assertion", await token(claims));
  if (init.body && !headers.has("Content-Type")) headers.set("Content-Type", "application/json");
  return worker.fetch(new Request(HOST + path, { ...init, headers }), env);
}

export interface Answer {
  status: number;
  /* The shapes are the assertions' business. */
  body: any;
}

/** An operation as the page calls it. */
export async function op(space: string, name: string, args: object = {}): Promise<Answer> {
  const res = await send(`/api/${space}/ops/${name}`, { method: "POST", body: JSON.stringify(args), headers: { Origin: HOST } });
  return { status: res.status, body: await res.json() };
}

export async function rpc(message: object, claims: Record<string, unknown> = HOME, path = "/mcp"): Promise<Response> {
  return send(path, { method: "POST", body: JSON.stringify({ jsonrpc: "2.0", id: 1, ...message }) }, claims);
}

/** A tool as an agent calls it. */
export async function tool(name: string, args: object = {}, claims?: Record<string, unknown>, path?: string): Promise<{ error: boolean; body: any }> {
  const { result } = (await (await rpc({ method: "tools/call", params: { name, arguments: args } }, claims, path)).json()) as any;
  return { error: result.isError === true, body: JSON.parse(result.content[0].text) };
}
