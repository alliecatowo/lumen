import { withBase } from "vitepress";

declare const __LUMEN_WASM_VERSION__: string | undefined;

export type WasmErrorKind = "network" | "unavailable" | "runtime-fault";

export type WasmLoadStage = "js-import" | "wasm-init";

export type WasmAssetFilename = "lumen_wasm.js" | "lumen_wasm_bg.wasm";

export type BuildWasmAssetUrlOptions = {
  reloadToken?: number;
  networkRetry?: number;
  version?: string;
};

export type LumenWasmLoadErrorOptions = {
  kind: WasmErrorKind;
  stage: WasmLoadStage;
  url: string;
  status?: number;
  cause?: unknown;
};

export class LumenWasmLoadError extends Error {
  readonly kind: WasmErrorKind;
  readonly stage: WasmLoadStage;
  readonly url: string;
  readonly status?: number;
  readonly cause?: unknown;

  constructor(message: string, options: LumenWasmLoadErrorOptions) {
    super(
      message,
      options.cause !== undefined ? { cause: options.cause } : undefined,
    );
    this.name = "LumenWasmLoadError";
    this.kind = options.kind;
    this.stage = options.stage;
    this.url = options.url;
    if (options.status !== undefined) {
      this.status = options.status;
    }
    if (options.cause !== undefined) {
      this.cause = options.cause;
    }
    Object.setPrototypeOf(this, new.target.prototype);
  }
}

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

const REQUIRED_WASM_EXPORTS = [
  "default",
  "check",
  "compile",
  "run",
  "run_snippet",
  "inspect",
  "version",
] as const;

const FETCH_WASM_STATUS_RE = /failed to fetch wasm:\s*(\d{3})/i;

// Only messages that a failed fetch or dynamic import actually produces. Broad
// words such as "fetch" or "abort" also appear in genuine runtime faults.
const NETWORK_ERROR_MESSAGE_RE =
  /failed to fetch|load failed|networkerror|network error|dynamically imported module|importing a module script failed|err_failed|err_internet|err_name_not_resolved|err_connection|err_timed_out|\beconn(?:refused|reset|aborted)\b|\benotfound\b|\betimedout\b/i;

let wasmPromise: Promise<WasmApi> | null = null;
let currentWasmApi: WasmApi | null = null;
let reloadCount = 0;
let networkRetryCount = 0;
let hasPendingNetworkRetry = false;
let wasmNeedsReload = false;
const inspectCache = new Map<string, InspectInfo>();
const MAX_INSPECT_CACHE = 1500;

function getErrorName(err: unknown): string {
  if (err instanceof Error) return err.name;
  if (
    typeof err === "object" &&
    err !== null &&
    "name" in err &&
    typeof (err as { name?: unknown }).name === "string"
  ) {
    return (err as { name: string }).name;
  }
  return "";
}

function getErrorMessage(err: unknown): string {
  if (err instanceof Error) return err.message;
  if (
    typeof err === "object" &&
    err !== null &&
    "message" in err &&
    typeof (err as { message?: unknown }).message === "string"
  ) {
    return (err as { message: string }).message;
  }
  return typeof err === "string" ? err : String(err);
}

function isWebAssemblyError(err: unknown): boolean {
  if (typeof WebAssembly !== "undefined") {
    if (
      err instanceof WebAssembly.CompileError ||
      err instanceof WebAssembly.LinkError ||
      err instanceof WebAssembly.RuntimeError
    ) {
      return true;
    }
  }
  const name = getErrorName(err);
  return (
    name === "CompileError" ||
    name === "LinkError" ||
    name === "RuntimeError" ||
    name === "WebAssembly.CompileError" ||
    name === "WebAssembly.LinkError" ||
    name === "WebAssembly.RuntimeError"
  );
}

function extractHttpStatus(err: unknown): number | undefined {
  if (err instanceof LumenWasmLoadError) {
    return err.status;
  }
  if (
    typeof err === "object" &&
    err !== null &&
    "status" in err &&
    typeof (err as { status?: unknown }).status === "number"
  ) {
    const code = (err as { status: number }).status;
    if (Number.isInteger(code) && code >= 100 && code <= 599) {
      return code;
    }
  }
  const match = getErrorMessage(err).match(FETCH_WASM_STATUS_RE);
  if (match) {
    return Number.parseInt(match[1], 10);
  }
  return undefined;
}

export function classifyWasmError(err: unknown): WasmErrorKind {
  if (err instanceof LumenWasmLoadError) {
    return err.kind;
  }

  if (isWebAssemblyError(err)) {
    return "runtime-fault";
  }

  const status = extractHttpStatus(err);
  if (status !== undefined) {
    return status === 404 || status === 410 ? "unavailable" : "network";
  }

  const name = getErrorName(err);
  if (name === "AbortError") {
    return "network";
  }

  // Anything else thrown while importing or instantiating (including a loader
  // that throws during evaluation) is a fault, not a connectivity problem.
  return NETWORK_ERROR_MESSAGE_RE.test(getErrorMessage(err))
    ? "network"
    : "runtime-fault";
}

function toLoadError(
  err: unknown,
  stage: WasmLoadStage,
  url: string,
): LumenWasmLoadError {
  if (err instanceof LumenWasmLoadError) {
    return err;
  }
  const kind = classifyWasmError(err);
  const status = extractHttpStatus(err);
  const rawMessage = getErrorMessage(err).trim();
  const detail =
    rawMessage.length > 0 ? rawMessage : getErrorName(err) || "Unknown error";
  const assetLabel =
    stage === "js-import"
      ? "Lumen WebAssembly loader"
      : "Lumen WebAssembly binary";
  const suffix = detail.includes(url) ? detail : `${url} (${detail})`;
  let message: string;
  if (kind === "network") {
    message =
      status !== undefined
        ? `Network error (HTTP ${status}) loading ${assetLabel}: ${suffix}. Check your connection and retry.`
        : `Network failure loading ${assetLabel}: ${suffix}. Check your connection and retry.`;
  } else if (kind === "unavailable") {
    message =
      status !== undefined
        ? `${assetLabel} is unavailable (HTTP ${status}): ${suffix}.`
        : `${assetLabel} is unavailable: ${suffix}.`;
  } else {
    message = `Failed to initialize ${assetLabel}: ${suffix}.`;
  }
  return new LumenWasmLoadError(message, {
    kind,
    stage,
    url,
    status,
    cause: err,
  });
}

export function getLumenWasmVersion(): string {
  return typeof __LUMEN_WASM_VERSION__ === "string"
    ? __LUMEN_WASM_VERSION__.trim()
    : "";
}

export function buildWasmAssetUrl(
  filename: WasmAssetFilename,
  options?: BuildWasmAssetUrlOptions,
): string {
  const baseUrl = withBase(`/wasm/${filename}`);
  const params = new URLSearchParams();

  const reloadToken = options?.reloadToken;
  if (
    typeof reloadToken === "number" &&
    Number.isFinite(reloadToken) &&
    reloadToken > 0
  ) {
    params.set("reload", String(Math.floor(reloadToken)));
  }

  const networkRetry = options?.networkRetry;
  if (
    typeof networkRetry === "number" &&
    Number.isFinite(networkRetry) &&
    networkRetry > 0
  ) {
    params.set("retry", String(Math.floor(networkRetry)));
  }

  const rawVersion =
    options && options.version !== undefined
      ? options.version
      : getLumenWasmVersion();
  const version = rawVersion.trim();
  if (version.length > 0) {
    params.set("v", version);
  }

  const query = params.toString();
  if (query.length === 0) {
    return baseUrl;
  }
  const separator = baseUrl.includes("?") ? "&" : "?";
  return `${baseUrl}${separator}${query}`;
}

function createWasmInitInput(
  wasmUrl: string,
  bypassCache: boolean,
): string | Request {
  if (!bypassCache || typeof Request !== "function") {
    return wasmUrl;
  }
  try {
    return new Request(wasmUrl, { cache: "no-store" });
  } catch {
    return wasmUrl;
  }
}

// The load currently in flight (first load or reload). Every caller shares it,
// so two can never initialise at once.
let pendingLoad: Promise<WasmApi> | null = null;

function markWasmFault() {
  currentWasmApi = null;
  inspectCache.clear();
  // A load in flight already replaces the faulted instance: keep it.
  if (pendingLoad) return;
  wasmNeedsReload = true;
  wasmPromise = null;
}

export function markWasmNeedsReload() {
  markWasmFault();
}

export function formatThrownWasmError(opName: string, err: unknown): string {
  if (err instanceof LumenWasmLoadError) {
    if (err.kind === "network") {
      return `Network error reloading WASM runtime during ${opName} — ${err.message}`;
    }
    if (err.kind === "unavailable") {
      return `WASM assets unavailable during ${opName} — ${err.message}`;
    }
  }
  const detail =
    err instanceof Error
      ? err.message
        ? `${err.name}: ${err.message}`
        : err.name
      : String(err);
  return `WASM runtime error during ${opName}: ${detail}. The runtime will reload automatically when you retry.`;
}

function loadLumenWasmModule(options?: {
  reloadToken?: number;
  networkRetry?: number;
}): Promise<WasmApi> {
  const reloadToken =
    options?.reloadToken && options.reloadToken > 0
      ? Math.floor(options.reloadToken)
      : 0;
  const networkRetry =
    options?.networkRetry && options.networkRetry > 0
      ? Math.floor(options.networkRetry)
      : 0;

  const jsUrl = buildWasmAssetUrl("lumen_wasm.js", {
    reloadToken,
    networkRetry,
  });
  const wasmUrl = buildWasmAssetUrl("lumen_wasm_bg.wasm", {
    reloadToken,
    networkRetry,
  });
  const bypassCache = reloadToken > 0 || networkRetry > 0;

  const pending = (async (): Promise<WasmApi> => {
    let wasmModule: Record<string, unknown>;
    try {
      wasmModule = (await import(/* @vite-ignore */ jsUrl)) as Record<
        string,
        unknown
      >;
    } catch (err) {
      throw toLoadError(err, "js-import", jsUrl);
    }

    const missingExports = REQUIRED_WASM_EXPORTS.filter(
      (name) =>
        !wasmModule ||
        typeof wasmModule !== "object" ||
        typeof wasmModule[name] !== "function",
    );
    if (missingExports.length > 0) {
      throw new LumenWasmLoadError(
        `WASM module at ${jsUrl} is missing required export(s): ${missingExports.join(", ")}`,
        {
          kind: "runtime-fault",
          stage: "js-import",
          url: jsUrl,
        },
      );
    }

    const wasmInit = wasmModule.default as (input?: {
      module_or_path: Response;
    }) => Promise<unknown>;
    const wasmInput = createWasmInitInput(wasmUrl, bypassCache);

    try {
      // Fetch here so an HTTP error keeps its status; the generated glue would
      // otherwise surface it as a MIME-type or compile error.
      const response = await fetch(wasmInput);
      if (!response.ok) {
        throw Object.assign(new Error(`HTTP ${response.status}`), {
          status: response.status,
        });
      }
      const type = response.headers.get("content-type") ?? "";
      if (type.startsWith("text/html")) {
        // An HTML fallback page served for a purged asset. Other types are
        // left to wasm-bindgen, which falls back to arrayBuffer() for them.
        throw new LumenWasmLoadError(
          `Lumen WebAssembly binary is unavailable: ${wasmUrl} (served as "${type}")`,
          { kind: "unavailable", stage: "wasm-init", url: wasmUrl },
        );
      }
      await wasmInit({ module_or_path: response });
    } catch (err) {
      throw toLoadError(err, "wasm-init", wasmUrl);
    }

    const loaded: WasmApi = {
      check: wasmModule.check as WasmApi["check"],
      compile: wasmModule.compile as WasmApi["compile"],
      run: wasmModule.run as WasmApi["run"],
      run_snippet: wasmModule.run_snippet as WasmApi["run_snippet"],
      inspect: wasmModule.inspect as WasmApi["inspect"],
      version: wasmModule.version as WasmApi["version"],
    };

    if (wasmPromise === pending) {
      currentWasmApi = loaded;
      wasmNeedsReload = false;
      hasPendingNetworkRetry = false;
      if (reloadToken > 0) {
        reloadCount = Math.max(reloadCount, reloadToken);
      }
    }
    return loaded;
  })();

  wasmPromise = pending;
  pendingLoad = pending;
  const settled = () => {
    if (pendingLoad === pending) pendingLoad = null;
  };
  pending.then(settled, settled);
  pending.catch((err: unknown) => {
    if (wasmPromise === pending) {
      wasmPromise = null;
      currentWasmApi = null;
      const kind = classifyWasmError(err);
      if (kind === "network" || kind === "unavailable") {
        hasPendingNetworkRetry = true;
        if (reloadToken > 0) {
          wasmNeedsReload = true;
        }
      } else {
        wasmNeedsReload = true;
        if (reloadToken > 0) {
          reloadCount = Math.max(reloadCount, reloadToken);
        }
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

  let networkRetry = 0;
  if (hasPendingNetworkRetry) {
    networkRetryCount += 1;
    networkRetry = networkRetryCount;
    hasPendingNetworkRetry = false;
  }
  return loadLumenWasmModule({ reloadToken: 0, networkRetry });
}

export function reloadLumenWasm(): Promise<WasmApi> {
  if (pendingLoad) return pendingLoad;
  wasmPromise = null;
  currentWasmApi = null;
  inspectCache.clear();
  wasmNeedsReload = false;

  const nextReloadToken = reloadCount + 1;
  let networkRetry = 0;
  if (hasPendingNetworkRetry) {
    networkRetryCount += 1;
    networkRetry = networkRetryCount;
    hasPendingNetworkRetry = false;
  }
  return loadLumenWasmModule({
    reloadToken: nextReloadToken,
    networkRetry,
  });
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
  if (current && !hasPendingNetworkRetry) {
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
