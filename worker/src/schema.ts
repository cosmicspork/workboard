// Checks an operation's arguments against its JSON Schema: the
// keywords those schemas use, and no others.
import { invalid } from "./errors";

export interface Schema {
  type?: string | string[];
  properties?: Record<string, Schema>;
  required?: string[];
  additionalProperties?: boolean;
  items?: Schema;
  enum?: unknown[];
  anyOf?: Schema[];
  $ref?: string;
  $defs?: Record<string, Schema>;
  [annotation: string]: unknown;
}

function typeOf(value: unknown): string {
  if (value === null) return "null";
  if (Array.isArray(value)) return "array";
  if (typeof value === "number") return Number.isSafeInteger(value) ? "integer" : "number";
  return typeof value;
}

function problem(schema: Schema, value: unknown, at: string, root: Schema): string | null {
  if (schema.$ref) {
    const target = root.$defs?.[schema.$ref.replace("#/$defs/", "")];
    if (!target) throw new Error(`unresolved ${schema.$ref}`);
    return problem(target, value, at, root);
  }
  if (schema.anyOf) {
    const found = schema.anyOf.map((s) => problem(s, value, at, root));
    return found.includes(null) ? null : found[0]!;
  }
  const type = typeOf(value);
  const allowed = schema.type === undefined ? null : [schema.type].flat();
  if (allowed && !allowed.includes(type)) return `${at} must be ${allowed.join(" or ")}`;
  if (schema.enum && !schema.enum.includes(value)) return `${at} must be one of ${schema.enum.join(", ")}`;
  if (type === "array" && schema.items) {
    for (const [i, item] of (value as unknown[]).entries()) {
      const bad = problem(schema.items, item, `${at}[${i}]`, root);
      if (bad) return bad;
    }
  }
  if (type === "object") {
    const object = value as Record<string, unknown>;
    const known = schema.properties ?? {};
    for (const [key, item] of Object.entries(object)) {
      if (!Object.hasOwn(known, key)) {
        if (schema.additionalProperties === false) return `unknown field \`${key}\``;
        continue;
      }
      const bad = problem(known[key]!, item, `\`${key}\``, root);
      if (bad) return bad;
    }
    for (const key of schema.required ?? []) if (!Object.hasOwn(object, key)) return `missing field \`${key}\``;
  }
  return null;
}

export function check(schema: Schema, value: unknown): void {
  const bad = problem(schema, value, "the input", schema);
  if (bad) throw invalid(`invalid input: ${bad}`);
}
