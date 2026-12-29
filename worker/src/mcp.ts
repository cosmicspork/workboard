// Workboard's tools over MCP, for one space: each POST carries one JSON-RPC
// message and is answered with one JSON body.
import { WorkboardError } from "./errors";
import { error, isJson, json, readBody } from "./http";
import { dispatch, TOOLS } from "./ops";
import type { Store } from "./store";

/** The protocol revisions this speaks, newest first. They differ in nothing used here. */
const VERSIONS = ["2025-11-25", "2025-06-18", "2025-03-26"];
const MAX_BYTES = 256 * 1024;

const instructions = (label: string) =>
  `Workboard tracks tasks and projects. This is the ${label} board, separate from any other. ` +
  "A task links to what is kept elsewhere (tickets, pull requests, documents); paste such a URL into board's query to find its task.";

interface Message {
  id?: unknown;
  method?: unknown;
  params?: { protocolVersion?: unknown; name?: unknown; arguments?: unknown };
}

export async function handleMcp(req: Request, store: Store, label: string): Promise<Response> {
  if (req.method !== "POST") {
    const res = error(405, "method_not_allowed", "POST one JSON-RPC message; there is no event stream here");
    res.headers.set("Allow", "POST");
    return res;
  }
  if (!isJson(req)) return error(415, "unsupported_media_type", "send Content-Type: application/json");
  const version = req.headers.get("MCP-Protocol-Version");
  if (version !== null && !VERSIONS.includes(version)) return error(400, "bad_protocol_version", `this speaks MCP ${VERSIONS.join(", ")}`);

  const body = await readBody(req, MAX_BYTES);
  if (body === null) return rpcError(null, -32600, `a call can be at most ${MAX_BYTES} bytes`, 413);
  let message: Message;
  try {
    message = JSON.parse(body) as Message;
  } catch {
    return rpcError(null, -32700, "not JSON", 400);
  }
  if (typeof message !== "object" || message === null || Array.isArray(message) || typeof message.method !== "string") {
    return rpcError(null, -32600, "send one JSON-RPC request", 400);
  }
  // A notification has no id and gets no answer.
  if (message.id === undefined || message.id === null) return new Response(null, { status: 202 });

  const answer = (result: unknown) => json({ jsonrpc: "2.0", id: message.id, result });
  switch (message.method) {
    case "initialize": {
      const asked = message.params?.protocolVersion;
      return answer({
          protocolVersion: typeof asked === "string" && VERSIONS.includes(asked) ? asked : VERSIONS[0],
          capabilities: { tools: {} },
          serverInfo: { name: "workboard", version: "1" },
          instructions: instructions(label),
        });
    }
    case "ping":
      return answer({});
    case "tools/list":
      return answer({ tools: TOOLS });
    case "tools/call": {
      const name = message.params?.name;
      if (typeof name !== "string" || !TOOLS.some((t) => t.name === name)) {
        return rpcError(message.id, -32602, `Workboard has no tool ${String(name)}`);
      }
      const content = (value: unknown) => [{ type: "text", text: JSON.stringify(value) }];
      try {
        return answer({ content: content(await dispatch(store, name, message.params?.arguments)) });
      } catch (e) {
        if (e instanceof WorkboardError) return answer({ content: content(e.body()), isError: true });
        throw e;
      }
    }
    default:
      return rpcError(message.id, -32601, `Workboard has no ${message.method}`);
  }
}

const rpcError = (id: unknown, code: number, message: string, status = 200): Response =>
  json({ jsonrpc: "2.0", id, error: { code, message } }, status);
