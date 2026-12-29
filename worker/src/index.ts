// Workboard on one host behind Cloudflare Access: the page and its API under
// /api/ for the operator, and each space's tools at /mcp/<space> for agents.
// This is the one place that decides who is calling and which space they get.
import { type Identity, verifyAccessJwt } from "./auth";
import type { Env, SpaceConfig } from "./env";
import { WorkboardError } from "./errors";
import { error, isJson, json, PAGE_CSP, readBody, withHeaders } from "./http";
import { handleMcp } from "./mcp";
import { dispatch } from "./ops";
import { Store } from "./store";

const MAX_BODY = 256 * 1024;
const MAX_IMPORT = 20 * 1024 * 1024;

export default {
  async fetch(req: Request, env: Env): Promise<Response> {
    const url = new URL(req.url);
    let res: Response;
    try {
      res = await route(req, env, url);
    } catch (e) {
      if (e instanceof WorkboardError) {
        res = json(e.body(), e.status);
      } else {
        console.error(e);
        res = error(500, "internal_error", "Something went wrong in Workboard; nothing was changed.");
      }
    }
    return withHeaders(res, res.ok && url.pathname.startsWith("/assets/"));
  },
} satisfies ExportedHandler<Env>;

async function route(req: Request, env: Env, url: URL): Promise<Response> {
  if (url.hostname !== env.HOST) return error(404, "not_found", "Not found.");
  // No preflight is ever answered, so a page on another origin can't send JSON here.
  if (req.method === "OPTIONS") return error(405, "method_not_allowed", "Preflight requests are not answered.");
  const safe = req.method === "GET" || req.method === "HEAD";
  if (!safe) {
    // Access's cookie proves who the browser belongs to, not which page wrote the request.
    const site = req.headers.get("Sec-Fetch-Site");
    const origin = req.headers.get("Origin");
    if ((site !== null && site !== "same-origin" && site !== "none") || (origin !== null && origin !== url.origin)) {
      return error(403, "forbidden", "Requests from other sites are not allowed.");
    }
  }
  const who = await verifyAccessJwt(req.headers.get("Cf-Access-Jwt-Assertion"), env);
  if (!who) return error(401, "unauthorized", "Missing or invalid Access token.");

  const [, top, ...rest] = url.pathname.split("/");
  if (top === "mcp" && rest.length <= 1) return mcp(req, env, who, rest[0] ?? null);
  // The page and its API are the person's; a service token has only the tools.
  if (who.service !== null || who.email === null) return error(403, "forbidden", "This is the operator's page. Agents use /mcp.");
  if (top === "api") return api(req, env, rest);
  if (!safe) return error(405, "method_not_allowed", "Method not allowed.");
  return page(req, env);
}

const spaceOf = (env: Env, name: string): SpaceConfig | null => (Object.hasOwn(env.SPACES, name) ? env.SPACES[name]! : null);

/**
 * A service token reaches the spaces that list it, and is told nothing of the
 * others. A person signed in through an MCP client reaches the space its URL
 * names. /mcp alone is a token's one space.
 */
async function mcp(req: Request, env: Env, who: Identity, named: string | null): Promise<Response> {
  const token = who.service;
  const mine = Object.keys(env.SPACES).filter((s) => token === null || Object.hasOwn(env.SPACES[s]!.agents, token));
  if (mine.length === 0) return error(403, "forbidden", "This token is not assigned to a space.");
  if (named === null && (token === null || mine.length > 1)) return error(400, "space_required", "Name the space in the URL: /mcp/<space>.");
  const space = named ?? mine[0]!;
  if (!mine.includes(space)) return error(403, "forbidden", "This token has no such space.");
  const name = token === null ? who.email : env.SPACES[space]!.agents[token] || token;
  return handleMcp(req, new Store(env.DB, space, `agent:${name}`), env.SPACES[space]!.label);
}

/** `spaces`, `<space>/ops/<op>` and `<space>/import`. */
async function api(req: Request, env: Env, path: string[]): Promise<Response> {
  if (req.method === "GET" && path.length === 1 && path[0] === "spaces") {
    return json(Object.entries(env.SPACES).map(([id, s]) => ({ id, label: s.label, tracon: s.tracon ?? null })));
  }
  const [space, action, op] = path;
  const importing = path.length === 2 && action === "import";
  if (req.method !== "POST" || !space || !spaceOf(env, space) || !(importing || (path.length === 3 && action === "ops"))) {
    return error(404, "not_found", "Not found.");
  }
  if (!isJson(req)) return error(400, "invalid_request", "JSON Content-Type is required.");
  const body = await readBody(req, importing ? MAX_IMPORT : MAX_BODY);
  if (body === null) return error(413, "invalid_request", "The request is too large.");
  let input: unknown;
  try {
    input = body === "" ? {} : JSON.parse(body);
  } catch {
    return error(400, "invalid_request", "Invalid JSON request.");
  }
  const store = new Store(env.DB, space, "operator");
  return json(importing ? await store.importBoard(input) : await dispatch(store, op!, input));
}

async function page(req: Request, env: Env): Promise<Response> {
  const res = await env.ASSETS.fetch(req);
  if (res.status === 404) return error(404, "not_found", "Not found.");
  const out = new Response(res.body, res);
  out.headers.set("Content-Security-Policy", PAGE_CSP);
  return out;
}
