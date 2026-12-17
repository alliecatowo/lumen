import { withBase } from "vitepress";

export type LumenResult = {
  to_json: () => string;
  free?: () => void;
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
  thrown?: boolean;
};

export type RunResponse = {
  ok?: string;
  stdout?: string[];
  value?: string;
  is_null?: boolean;
  entry?: string;
  error?: string;
  thrown?: boolean;
};

export type CheckResponse = {
  ok?: string;
  error?: string;
  thrown?: boolean;
};

let wasmPromise: Promise<WasmApi> | null = null;
let currentWasmApi: WasmApi | null = null;
let reloadCount = 0;
let wasmNeedsReload = false;
const inspectCache = new Map<string, InspectInfo>();
const MAX_INSPECT_CACHE = 1500;

function markWasmFault() {
  wasmNeedsReload = true;
  wasmPromise = null;
  currentWasmApi = null;
  inspectCache.clear();
}

export function markWasmNeedsReload() {
  markWasmFault();
}

export function formatThrownWasmError(opName: string, err: unknown): string {
  const detail =
    err instanceof Error
      ? err.message
        ? `${err.name}: ${err.message}`
        : err.name
      : String(err);
  return `WASM runtime error during ${opName}: ${detail}. The runtime will reload automatically when you retry.`;
}

function loadLumenWasmModule(reloadToken?: number): Promise<WasmApi> {
  const baseUrl = withBase("/wasm/lumen_wasm.js");
  const moduleUrl =
    reloadToken && reloadToken > 0
      ? `${baseUrl}?reload=${reloadToken}`
      : baseUrl;

  const pending = (async () => {
    const wasmModule = await import(/* @vite-ignore */ moduleUrl);
    await wasmModule.default();
    const loaded: WasmApi = {
      check: wasmModule.check,
      compile: wasmModule.compile,
      run: wasmModule.run,
      run_snippet: wasmModule.run_snippet,
      inspect: wasmModule.inspect,
      version: wasmModule.version,
    };
    if (wasmPromise === pending) {
      currentWasmApi = loaded;
      wasmNeedsReload = false;
    }
    return loaded;
  })();

  wasmPromise = pending;
  pending.catch(() => {
    if (wasmPromise === pending) {
      wasmPromise = null;
      currentWasmApi = null;
      if (reloadToken && reloadToken > 0) {
        wasmNeedsReload = true;
      }
    }
  });
  return pending;
}

export function initLumenWasm(): Promise<WasmApi> {
  if (wasmNeedsReload) {
    return reloadLumenWasm();
  }
  if (wasmPromise) return wasmPromise;
  return loadLumenWasmModule();
}

export function reloadLumenWasm(): Promise<WasmApi> {
  wasmPromise = null;
  currentWasmApi = null;
  inspectCache.clear();
  wasmNeedsReload = false;
  reloadCount += 1;
  return loadLumenWasmModule(reloadCount);
}

export async function ensureLumenWasm(
  current?: WasmApi | null,
): Promise<WasmApi> {
  if (wasmNeedsReload) {
    return reloadLumenWasm();
  }
  if (current && current === currentWasmApi) {
    return current;
  }
  if (wasmPromise) {
    return wasmPromise;
  }
  if (current) {
    return current;
  }
  return initLumenWasm();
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

function invokeWasmExport<T extends { error?: string }>(
  opName: string,
  call: () => LumenResult,
  parseFallback: string,
): T & { thrown?: boolean } {
  let rawJson: string;
  try {
    const result = call();
    try {
      rawJson = result.to_json();
    } finally {
      if (typeof result.free === "function") {
        try {
          result.free();
        } catch {
          // Ignore free errors if the WASM instance already trapped.
        }
      }
    }
  } catch (err) {
    markWasmFault();
    return {
      error: formatThrownWasmError(opName, err),
      thrown: true,
    } as T & { thrown?: boolean };
  }

  try {
    return JSON.parse(rawJson) as T & { thrown?: boolean };
  } catch {
    return { error: parseFallback } as T & { thrown?: boolean };
  }
}

export function inspectSnippet(api: WasmApi, source: string): InspectInfo {
  const compiledSource = toCompilerSource(source);
  const cached = inspectCache.get(compiledSource);
  if (cached) return cached;

  const parsed = invokeWasmExport<{ ok?: string; error?: string }>(
    "inspect",
    () => api.inspect(compiledSource),
    "Failed to parse inspection JSON.",
  );

  if (parsed.thrown) {
    return fallbackInspectError(
      parsed.error ??
        "WASM runtime error during inspect. The runtime will reload automatically when you retry.",
      true,
    );
  }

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

function fallbackInspectError(reason: string, thrown = false): InspectInfo {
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
    ...(thrown ? { thrown: true } : {}),
  };
}

export function checkSnippet(api: WasmApi, source: string): CheckResponse {
  return invokeWasmExport<CheckResponse>(
    "check",
    () => api.check(toCompilerSource(source)),
    "Failed to parse WASM check response.",
  );
}

export function runSnippet(
  api: WasmApi,
  source: string,
  cellName?: string | null,
): RunResponse {
  const target = cellName && cellName.trim().length > 0 ? cellName : undefined;
  return invokeWasmExport<RunResponse>(
    "run_snippet",
    () => api.run_snippet(toCompilerSource(source), target),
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
