export function json(body: unknown, status = 200, headers: Record<string, string> = {}): Response {
  return new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json; charset=utf-8", ...headers } });
}

export const error = (status: number, code: string, message: string): Response => json({ error: code, message }, status);

/** The page runs only its own files, talks only to its own origin, and is never framed. */
export const PAGE_CSP = [
  "default-src 'none'",
  "script-src 'self'",
  "style-src 'self'",
  "style-src-attr 'unsafe-inline'",
  "font-src 'self'",
  "img-src 'self' data:",
  "connect-src 'self'",
  "manifest-src 'self'",
  "worker-src 'self'",
  "base-uri 'none'",
  "form-action 'none'",
  "frame-ancestors 'none'",
].join("; ");

/** Headers every response carries. Nothing is stored but build files, whose names carry their content hash. */
export function withHeaders(res: Response, immutable: boolean): Response {
  const out = new Response(res.body, res);
  out.headers.set("Cache-Control", immutable ? "private, max-age=31536000, immutable" : "no-store");
  out.headers.set("X-Content-Type-Options", "nosniff");
  out.headers.set("Referrer-Policy", "no-referrer");
  out.headers.set("X-Frame-Options", "DENY");
  out.headers.set("Cross-Origin-Resource-Policy", "same-origin");
  return out;
}

export const isJson = (req: Request): boolean =>
  (req.headers.get("Content-Type") ?? "").split(";")[0]!.trim().toLowerCase() === "application/json";

/** The body, or null when it is over `max` bytes. */
export async function readBody(req: Request, max: number): Promise<string | null> {
  if (Number(req.headers.get("Content-Length") ?? 0) > max) return null;
  const body = await req.arrayBuffer();
  return body.byteLength > max ? null : new TextDecoder().decode(body);
}
