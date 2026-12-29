// Links to things kept elsewhere: tickets, pull requests, documents. Only the
// URL is known; nothing here is ever fetched. The page imports this file too.

export interface Link {
  url: string;
  label: string | null;
}

/** A short name read from a URL's own shape, or null when it has none known. */
export function shortName(raw: string): string | null {
  if (!URL.canParse(raw)) return null;
  const url = new URL(raw);
  const parts = url.pathname.split("/").filter(Boolean);
  // Jira, Cloud or Data Center: /browse/ABC-123, or a board with the issue picked.
  const issue = /^[A-Za-z][A-Za-z0-9_]*-\d+$/;
  const browse = parts[parts.indexOf("browse") + 1];
  if (parts.includes("browse") && browse && issue.test(browse)) return browse.toUpperCase();
  const picked = url.searchParams.get("selectedIssue");
  if (picked && issue.test(picked)) return picked.toUpperCase();
  if (url.hostname === "github.com") {
    const [, repo, kind, ref] = parts;
    if (repo && ref && (kind === "issues" || kind === "pull") && /^\d+$/.test(ref)) return `${repo}#${ref}`;
    if (repo && ref && kind === "commit") return `${repo}@${ref.slice(0, 7)}`;
    if (repo && !kind) return repo;
  }
  // Tracon serves its interface from any host, so these go by path.
  const [kind, a, b] = parts;
  if (parts.length === 3 && kind === "docs" && a && b) return b;
  if (parts.length === 2 && a && (kind === "sessions" || kind === "reviews")) return `${kind.slice(0, -1)} ${a.slice(0, 8)}`;
  return null;
}

/** What to show for a link: its label, else its short name, else its host and path. */
export function linkName(link: Link): string {
  if (link.label) return link.label;
  const short = shortName(link.url);
  if (short || !URL.canParse(link.url)) return short ?? link.url;
  const url = new URL(link.url);
  return url.hostname + (url.pathname === "/" ? "" : url.pathname);
}

/** A URL without what varies between two copies of the same address. */
function bare(raw: string): string {
  if (!URL.canParse(raw)) return raw.trim().toLowerCase();
  const url = new URL(raw);
  return (url.host + url.pathname.replace(/\/+$/, "") + url.search).toLowerCase();
}

interface Searched {
  title: string;
  next_action: string;
  notes: string;
  tags: string[];
  links: Link[];
}

/**
 * Whether a task matches what was typed: text in the task or its links, or a
 * pasted URL that is one of its links, however that copy of it was dressed up.
 */
export function matches(task: Searched, query: string): boolean {
  const needle = query.trim().toLowerCase();
  if (!needle) return true;
  if (/^https?:\/\//.test(needle)) {
    const name = shortName(query.trim());
    const host = URL.canParse(needle) ? new URL(needle).host : "";
    if (task.links.some((l) => bare(l.url) === bare(query.trim()) || (name !== null && shortName(l.url) === name && new URL(l.url).host === host))) return true;
  }
  const text = [task.title, task.next_action, task.notes, ...task.tags, ...task.links.flatMap((l) => [l.url, linkName(l)])];
  return text.some((t) => t.toLowerCase().includes(needle));
}

/** A repository's remote URL as `host/owner/name`, or null when it isn't one. */
export function repoIdentity(remote: string): string | null {
  const found = /^(?:[a-z]+:\/\/)?(?:[^@/]+@)?([^/:]+)(?::\d+(?=\/))?[/:]+(.+?)(?:\.git)?\/*$/i.exec(remote.trim());
  return found ? `${found[1]!.toLowerCase()}/${found[2]}` : null;
}

/** Tracon's Home with a prompt filled in for this task. It starts nothing. */
export function startInTracon(tracon: string, task: Searched, repoRemote: string | null, origin: string): string {
  const seeAlso = task.links.map((l) => `- ${linkName(l)}: ${l.url}`).join("\n");
  const prompt = [task.title, task.next_action && `Next action: ${task.next_action}`, task.notes, seeAlso && `Links:\n${seeAlso}`].filter(Boolean).join("\n\n");
  const params = new URLSearchParams({ prompt, title: task.title, origin });
  const repository = repoRemote && repoIdentity(repoRemote);
  if (repository) params.set("repository", repository);
  return `${tracon.replace(/\/+$/, "")}/#${params}`;
}
