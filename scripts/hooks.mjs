// Node ESM resolve hook: maps the absolute URLs used by compiled modules (/_elc/*.js, /m/*.js) to a dist directory.
import { pathToFileURL } from "node:url";
import path from "node:path";

export async function resolve(specifier, context, nextResolve) {
  if (specifier.startsWith("/_elc/") || specifier.startsWith("/m/")) {
    const dist = process.env.ELC_DIST;
    return nextResolve(pathToFileURL(path.join(dist, specifier)).href, context);
  }
  return nextResolve(specifier, context);
}
