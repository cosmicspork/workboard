/** A refusal, as the HTTP API and the tools both answer it. */
export class WorkboardError extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    message: string,
  ) {
    super(message);
  }

  body(): Record<string, string> {
    return { error: this.code, message: this.message };
  }
}

export const invalid = (message: string) => new WorkboardError(400, "invalid_request", message);
export const notFound = () => new WorkboardError(404, "not_found", "Not found.");
export const conflict = () => new WorkboardError(409, "task_conflict", "This changed elsewhere. Reload it before saving.");
