// Node ESM resolve hook: maps the root-absolute URLs used by compiled modules (/_elc/*.js, /<Module>.js, local files)
// to a dist directory.
import { existsSync } from "node:fs";
import { pathToFileURL } from "node:url";
import path from "node:path";

export async function resolve(specifier, context, nextResolve) {
  const dist = process.env.ELC_DIST;
  if (specifier.startsWith("/") && existsSync(path.join(dist, specifier))) {
    return nextResolve(pathToFileURL(path.join(dist, specifier)).href, context);
  }
  return nextResolve(specifier, context);
}
