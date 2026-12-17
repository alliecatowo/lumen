import { withBase } from "vitepress";

export type LumenResult = {
  to_json: () => string;
};

export type WasmApi = {
  check: (source: string) => LumenResult;
  compile: (source: string) => LumenResult;
  run: (source: string, cellName?: string) => LumenResult;
  run_snippet: (source: string, cellName?: string) => LumenResult;
  inspect: (source: string) => LumenResult;
  version: () => string;
};

export type InspectCell = {
  name: string;
  params: string[];
  returns: string | null;
  zero_arg: boolean;
};

export type InspectKind =
  | "runnable"
  | "fragment"
  | "requires_tools"
  | "requires_imports"
  | "non_runnable";

export type InspectMode =
  | "explicit_main"
  | "entry_cell"
  | "snippet_harness"
  | "none";

export type InspectInfo = {
  kind: InspectKind;
  mode: InspectMode;
  compiles: boolean;
  has_explicit_main: boolean;
  has_top_level_script: boolean;
  default_entry: string | null;
  entry_cells: string[];
  cells: InspectCell[];
  types: string[];
  tools: string[];
  imports: string[];
  reason: string | null;
};

export type RunResponse = {
  ok?: string;
  stdout?: string[];
  value?: string;
  is_null?: boolean;
  entry?: string;
  error?: string;
};

export type CheckResponse = {
  ok?: string;
  error?: string;
};

let wasmPromise: Promise<WasmApi> | null = null;
const inspectCache = new Map<string, InspectInfo>();
const MAX_INSPECT_CACHE = 1500;

export function initLumenWasm(): Promise<WasmApi> {
  if (wasmPromise) return wasmPromise;
  wasmPromise = (async () => {
    const moduleUrl = withBase("/wasm/lumen_wasm.js");
    const wasmModule = await import(/* @vite-ignore */ moduleUrl);
    await wasmModule.default();
    return {
      check: wasmModule.check,
      compile: wasmModule.compile,
      run: wasmModule.run,
      run_snippet: wasmModule.run_snippet,
      inspect: wasmModule.inspect,
      version: wasmModule.version,
    } satisfies WasmApi;
  })();
  wasmPromise.catch(() => {
    wasmPromise = null;
  });
  return wasmPromise;
}

export function toCompilerSource(source: string): string {
  const normalized = source.replace(/\r\n/g, "\n");
  const lines = normalized.split("\n");
  const hasFencedLumen = lines.some((line) =>
    /^\s*`{3,}\s*(lumen|lm)\s*$/i.test(line),
  );
  if (hasFencedLumen) {
    return normalized;
  }

  const directives: string[] = [];
  const bodyLines: string[] = [];
  let seenCode = false;
  for (const line of lines) {
    const trimmed = line.trim();
    if (!seenCode && trimmed.startsWith("@")) {
      directives.push(trimmed);
    } else {
      if (trimmed.length > 0 && !trimmed.startsWith("#")) seenCode = true;
      bodyLines.push(line);
    }
  }

  const body = bodyLines.join("\n");
  let maxTicks = 0;
  for (const line of bodyLines) {
    const match = line.trim().match(/^(`+)/);
    if (match && match[1].length > maxTicks) {
      maxTicks = match[1].length;
    }
  }
  const fence = "`".repeat(Math.max(3, maxTicks + 1));
  const prefix = directives.length > 0 ? `${directives.join("\n")}\n\n` : "";
  const trailingNewline = body.endsWith("\n") ? "" : "\n";
  return `${prefix}${fence}lumen\n${body}${trailingNewline}${fence}`;
}

function parseJson<T>(result: LumenResult, fallbackErr: string): T {
  try {
    return JSON.parse(result.to_json()) as T;
  } catch {
    return { error: fallbackErr } as unknown as T;
  }
}

export function inspectSnippet(api: WasmApi, source: string): InspectInfo {
  const compiledSource = toCompilerSource(source);
  const cached = inspectCache.get(compiledSource);
  if (cached) return cached;

  const parsed = parseJson<{ ok?: string; error?: string }>(
    api.inspect(compiledSource),
    "Failed to parse inspection JSON.",
  );

  let info: InspectInfo;
  if (parsed.ok) {
    try {
      info = JSON.parse(parsed.ok) as InspectInfo;
    } catch {
      info = fallbackInspectError("Failed to decode snippet metadata.");
    }
  } else {
    info = fallbackInspectError(parsed.error ?? "Inspection failed.");
  }

  if (inspectCache.size >= MAX_INSPECT_CACHE) {
    inspectCache.clear();
  }
  inspectCache.set(compiledSource, info);
  return info;
}

function fallbackInspectError(reason: string): InspectInfo {
  return {
    kind: "non_runnable",
    mode: "none",
    compiles: false,
    has_explicit_main: false,
    has_top_level_script: false,
    default_entry: null,
    entry_cells: [],
    cells: [],
    types: [],
    tools: [],
    imports: [],
    reason,
  };
}

export function checkSnippet(api: WasmApi, source: string): CheckResponse {
  return parseJson<CheckResponse>(
    api.check(toCompilerSource(source)),
    "Failed to parse WASM check response.",
  );
}

export function runSnippet(
  api: WasmApi,
  source: string,
  cellName?: string | null,
): RunResponse {
  const target = cellName && cellName.trim().length > 0 ? cellName : undefined;
  return parseJson<RunResponse>(
    api.run_snippet(toCompilerSource(source), target),
    "Failed to parse WASM run response.",
  );
}

export function formatRunOutput(res: RunResponse, inspect?: InspectInfo | null): string {
  if (res.error) return res.error;
  if (
    res.is_null &&
    (!res.stdout || res.stdout.length === 0) &&
    inspect?.has_top_level_script
  ) {
    return "Ran cleanly (no printed output or return value).";
  }
  return res.ok ?? "OK";
}

export function formatCellSignature(cell: InspectCell): string {
  const base = `${cell.name}(${cell.params.join(", ")})`;
  return cell.returns ? `${base} -> ${cell.returns}` : base;
}
