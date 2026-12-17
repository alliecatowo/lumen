<script setup lang="ts">
import { nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { useData, useRoute, useRouter, withBase } from "vitepress";
import {
  checkSnippet,
  ensureLumenWasm,
  formatRunOutput,
  formatThrownWasmError,
  initLumenWasm,
  inspectSnippet,
  markWasmNeedsReload,
  reloadLumenWasm,
  runSnippet,
  type InspectInfo,
  type WasmApi,
} from "../lumen-runtime";
import { openInPlayground, toRouteRelativePath } from "../playground-state";

const { site } = useData();
const route = useRoute();
const router = useRouter();

const api = ref<WasmApi | null>(null);
const wasmFailed = ref(false);

let observer: MutationObserver | null = null;
let rescanTimer: ReturnType<typeof setTimeout> | null = null;
let batchTimer: ReturnType<typeof setTimeout> | null = null;
let scanGeneration = 0;

const processedBlocks = new WeakMap<HTMLElement, string>();

function getBlockCode(block: HTMLElement): string | null {
  const codeEl = block.querySelector("pre > code") ?? block.querySelector("code");
  const text = codeEl?.textContent ?? null;
  if (!text || text.trim().length === 0) return null;
  return text;
}

function getToolbar(block: HTMLElement): HTMLElement {
  let toolbar = block.querySelector(":scope > .lumen-code-toolbar") as HTMLElement | null;
  if (!toolbar) {
    toolbar = document.createElement("div");
    toolbar.className = "lumen-code-toolbar";
    block.appendChild(toolbar);
  }
  return toolbar;
}

function clearOutput(block: HTMLElement) {
  const existing = block.querySelector(":scope > .lumen-inline-output");
  if (existing) existing.remove();
}

function showOutput(block: HTMLElement, content: string, isError: boolean) {
  clearOutput(block);

  const wrapper = document.createElement("div");
  wrapper.className = `lumen-inline-output ${isError ? "error" : "success"}`;
  wrapper.setAttribute("role", "status");

  const header = document.createElement("div");
  header.className = "lumen-inline-output-header";

  const label = document.createElement("span");
  label.className = "lumen-inline-output-label";
  label.textContent = isError ? "Diagnostic" : "Output";

  const closeBtn = document.createElement("button");
  closeBtn.type = "button";
  closeBtn.className = "lumen-inline-output-close";
  closeBtn.setAttribute("aria-label", "Dismiss output");
  closeBtn.textContent = "×";
  closeBtn.addEventListener("click", () => wrapper.remove());

  header.appendChild(label);
  header.appendChild(closeBtn);

  const pre = document.createElement("pre");
  pre.className = "lumen-inline-output-body";
  pre.textContent = content;

  wrapper.appendChild(header);
  wrapper.appendChild(pre);
  block.appendChild(wrapper);
}

function makeButton(
  label: string,
  className: string,
  onClick: () => void | Promise<void>,
  title?: string,
): HTMLButtonElement {
  const btn = document.createElement("button");
  btn.type = "button";
  btn.className = `lumen-toolbar-btn ${className}`;
  btn.textContent = label;
  if (title) btn.title = title;
  btn.addEventListener("click", () => {
    void Promise.resolve(onClick()).catch(() => {});
  });
  return btn;
}

function makeCheckButton(
  block: HTMLElement,
  code: string,
  info: InspectInfo,
  mode: "standard" | "illustrative",
): HTMLButtonElement {
  const checkBtn = makeButton("Check", "secondary", async () => {
    if (!api.value || checkBtn.disabled) return;
    checkBtn.disabled = true;
    const original = checkBtn.textContent ?? "Check";
    checkBtn.textContent = "Checking…";
    try {
      const activeApi = await ensureLumenWasm(api.value);
      api.value = activeApi;
      const res = checkSnippet(activeApi, code);
      if (res.thrown) {
        showOutput(
          block,
          res.error ??
            "WASM runtime error during check. The runtime will reload automatically when you retry.",
          true,
        );
      } else if (mode === "illustrative") {
        if (res.error && !info.reason?.includes("Comments or empty")) {
          showOutput(block, res.error, true);
        } else {
          showOutput(
            block,
            info.reason ??
              res.error ??
              "Illustrative fragment (cannot run standalone).",
            !res.ok,
          );
        }
      } else if (res.error) {
        showOutput(block, res.error, true);
      } else {
        const detail = info.reason ? `\n${info.reason}` : "";
        showOutput(block, `Type-check OK.${detail}`, false);
      }
    } catch (err) {
      markWasmNeedsReload();
      showOutput(block, formatThrownWasmError("check", err), true);
    } finally {
      checkBtn.disabled = false;
      checkBtn.textContent = original;
    }
  });
  return checkBtn;
}

function makeBadge(text: string, variant: string, title?: string): HTMLSpanElement {
  const span = document.createElement("span");
  span.className = `lumen-toolbar-badge ${variant}`;
  span.textContent = text;
  if (title) span.title = title;
  return span;
}

function makeToolbarNote(text: string): HTMLSpanElement {
  const span = document.createElement("span");
  span.className = "lumen-toolbar-note";
  span.textContent = text;
  return span;
}

function makeThrownInspectInfo(reason: string): InspectInfo {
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
    thrown: true,
  };
}

function isInsideLocalExample(block: HTMLElement): boolean {
  return (
    Boolean(block.closest(".example-block")) &&
    Boolean(document.querySelector(".wasm-playground"))
  );
}

function makeRetryButton(block: HTMLElement, code: string): HTMLButtonElement {
  const retryBtn = makeButton(
    "Retry",
    "primary",
    async () => {
      if (retryBtn.disabled) return;
      retryBtn.disabled = true;
      retryBtn.textContent = "Retrying…";

      // Immediately replace stale error badge/note and clear stale output/entry before reloading.
      const meta = block.querySelector(
        ":scope > .lumen-code-toolbar > .lumen-toolbar-meta",
      );
      if (meta) {
        meta.replaceChildren(makeBadge("Retrying…", "loading"));
      }
      clearOutput(block);
      delete block.dataset.lumenEntry;
      block.dataset.lumenStatus = "retrying";

      try {
        const reloaded = await reloadLumenWasm();
        api.value = reloaded;

        let freshInfo: InspectInfo;
        try {
          freshInfo = inspectSnippet(reloaded, code);
        } catch (err) {
          markWasmNeedsReload();
          freshInfo = makeThrownInspectInfo(formatThrownWasmError("inspect", err));
        }

        processedBlocks.set(block, code);
        renderInspectedToolbar(block, code, freshInfo);
      } catch (err) {
        markWasmNeedsReload();
        processedBlocks.set(block, code);
        renderInspectedToolbar(
          block,
          code,
          makeThrownInspectInfo(formatThrownWasmError("inspect", err)),
        );
      }
    },
    "Reload WASM runtime and re-inspect this snippet",
  );
  return retryBtn;
}

function renderLoadingToolbar(block: HTMLElement, code: string) {
  block.dataset.lumenStatus = wasmFailed.value ? "unavailable" : "loading";
  delete block.dataset.lumenEntry;

  const toolbar = getToolbar(block);
  if (!wasmFailed.value) {
    toolbar.replaceChildren(makeBadge("Checking…", "loading"));
    return;
  }

  const left = document.createElement("div");
  left.className = "lumen-toolbar-meta";
  left.appendChild(
    makeBadge(
      "WASM unavailable",
      "muted",
      "WebAssembly runtime failed to load — click Retry to reload",
    ),
  );

  const right = document.createElement("div");
  right.className = "lumen-toolbar-actions";

  const retryBtn = makeButton(
    "Retry",
    "primary",
    async () => {
      if (retryBtn.disabled) return;
      retryBtn.disabled = true;
      retryBtn.textContent = "Retrying…";
      left.replaceChildren(makeBadge("Retrying…", "loading"));
      clearOutput(block);
      delete block.dataset.lumenEntry;
      block.dataset.lumenStatus = "retrying";
      wasmFailed.value = false;

      try {
        const reloaded = await reloadLumenWasm();
        api.value = reloaded;
        block.dataset.lumenStatus = "loading";
        scanCodeBlocks();
      } catch (err) {
        console.warn("WASM reload failed:", err);
        wasmFailed.value = true;
        api.value = null;
        block.dataset.lumenStatus = "unavailable";
        renderLoadingToolbar(block, code);
      }
    },
    "Reload WebAssembly runtime",
  );
  right.appendChild(retryBtn);

  if (!isInsideLocalExample(block)) {
    right.appendChild(
      makeButton(
        "Playground",
        "ghost",
        () => openPlaygroundFromBlock(code, null),
        "Open this snippet in the Lumen Playground",
      ),
    );
  }

  toolbar.replaceChildren(left, right);
}

function openPlaygroundFromBlock(code: string, entry: string | null) {
  openInPlayground(
    {
      source: code,
      entry,
      originPath: toRouteRelativePath(route.path, site.value.base),
      originTitle: typeof document !== "undefined" ? document.title : undefined,
    },
    router,
    withBase("/playground"),
  );
}

function renderInspectedToolbar(block: HTMLElement, code: string, info: InspectInfo) {
  block.dataset.lumenStatus = info.thrown ? "error" : info.kind;
  if (info.default_entry) {
    block.dataset.lumenEntry = info.default_entry;
  } else {
    delete block.dataset.lumenEntry;
  }
  if (!info.thrown) {
    clearOutput(block);
  }

  const toolbar = getToolbar(block);
  const left = document.createElement("div");
  left.className = "lumen-toolbar-meta";

  const right = document.createElement("div");
  right.className = "lumen-toolbar-actions";

  const insideLocalExample = isInsideLocalExample(block);

  if (info.kind === "runnable") {
    let badgeText = "Runnable";
    let badgeTitle = "Executable Lumen program";
    let runLabel = "Run";

    if (info.mode === "entry_cell" && info.default_entry) {
      badgeText = `Entry: ${info.default_entry}()`;
      badgeTitle =
        info.entry_cells.length > 1
          ? `Runnable zero-argument entry cells: ${info.entry_cells.join(", ")}`
          : `Runnable zero-argument cell: ${info.default_entry}()`;
      if (info.default_entry !== "main") {
        runLabel = `Run ${info.default_entry}()`;
      }
    } else if (info.mode === "snippet_harness") {
      badgeText = "Snippet";
      badgeTitle = "Top-level Lumen snippet executed by the docs snippet runner";
    }

    left.appendChild(makeBadge(badgeText, "runnable", badgeTitle));

    const runBtn = makeButton(runLabel, "primary", async () => {
      if (!api.value || runBtn.disabled) return;
      runBtn.disabled = true;
      const original = runBtn.textContent ?? runLabel;
      runBtn.textContent = "Running…";
      try {
        const activeApi = await ensureLumenWasm(api.value);
        api.value = activeApi;
        const res = runSnippet(activeApi, code, info.default_entry);
        if (res.thrown) {
          showOutput(
            block,
            res.error ??
              "WASM runtime error during run_snippet. The runtime will reload automatically when you retry.",
            true,
          );
        } else if (res.error) {
          showOutput(block, res.error, true);
        } else {
          const text = formatRunOutput(res, info);
          const display =
            info.mode === "entry_cell" && res.entry && res.entry !== "main"
              ? text.includes("\n")
                ? `${res.entry}() =>\n${text}`
                : `${res.entry}() => ${text}`
              : text;
          showOutput(block, display, false);
        }
      } catch (err) {
        markWasmNeedsReload();
        showOutput(block, formatThrownWasmError("run_snippet", err), true);
      } finally {
        runBtn.disabled = false;
        runBtn.textContent = original;
      }
    });
    right.appendChild(runBtn);
  } else if (info.kind === "fragment") {
    left.appendChild(
      makeBadge(
        "Fragment",
        "fragment",
        info.reason ?? "Library declaration or parameterized cell without main()",
      ),
    );
    right.appendChild(makeCheckButton(block, code, info, "standard"));
  } else if (info.kind === "requires_tools") {
    left.appendChild(
      makeBadge(
        "CLI · Tools",
        "tools",
        info.reason ?? "Requires external tool providers via local CLI",
      ),
    );
    right.appendChild(makeCheckButton(block, code, info, "standard"));
  } else if (info.kind === "requires_imports") {
    left.appendChild(
      makeBadge(
        "Multi-file",
        "imports",
        info.reason ?? "Requires local module files via lumen run",
      ),
    );
    right.appendChild(
      makeButton("Info", "secondary", () => {
        showOutput(
          block,
          info.reason ??
            "This snippet imports local modules and requires `lumen run` locally.",
          false,
        );
      }),
    );
  } else if (info.thrown) {
    left.appendChild(
      makeBadge(
        "Runtime error",
        "runtime-error",
        info.reason ?? "WASM runtime error during inspect — click Retry to reload",
      ),
    );
    left.appendChild(
      makeToolbarNote("WASM inspect failed — click Retry to reload"),
    );
    right.appendChild(makeRetryButton(block, code));
    showOutput(
      block,
      info.reason ??
        "WASM runtime error during inspect. Click Retry to reload the runtime.",
      true,
    );
  } else {
    left.appendChild(
      makeBadge(
        "Illustrative",
        "non-runnable",
        "Illustrative or incomplete snippet — cannot run standalone",
      ),
    );
    right.appendChild(makeCheckButton(block, code, info, "illustrative"));
  }

  if (!insideLocalExample) {
    right.appendChild(
      makeButton(
        "Playground",
        "ghost",
        () => openPlaygroundFromBlock(code, info.default_entry),
        "Open this snippet in the Lumen Playground",
      ),
    );
  }

  toolbar.replaceChildren(left, right);
}

function isInViewport(el: HTMLElement): boolean {
  const rect = el.getBoundingClientRect();
  return rect.bottom >= 0 && rect.top <= (window.innerHeight || 800);
}

function scanCodeBlocks() {
  if (typeof document === "undefined") return;
  const generation = ++scanGeneration;
  if (batchTimer) {
    clearTimeout(batchTimer);
    batchTimer = null;
  }

  const allBlocks = Array.from(
    document.querySelectorAll<HTMLElement>('div[class*="language-lumen"]'),
  ).filter((block) => !block.closest(".wasm-playground"));

  const pending: Array<{ block: HTMLElement; code: string }> = [];

  const expectedInitialStatus = wasmFailed.value ? "unavailable" : "loading";

  for (const block of allBlocks) {
    const code = getBlockCode(block);
    if (!code) continue;

    const prevCode = processedBlocks.get(block);
    const hasToolbar = Boolean(block.querySelector(":scope > .lumen-code-toolbar"));
    const status = block.dataset.lumenStatus;

    if (api.value) {
      if (
        prevCode === code &&
        hasToolbar &&
        status &&
        status !== "loading" &&
        status !== "unavailable"
      ) {
        continue;
      }
      processedBlocks.set(block, code);
      if (!hasToolbar) {
        renderLoadingToolbar(block, code);
      }
      pending.push({ block, code });
    } else {
      if (status === "retrying") {
        continue;
      }
      if (prevCode === code && hasToolbar && status === expectedInitialStatus) {
        continue;
      }
      processedBlocks.set(block, code);
      renderLoadingToolbar(block, code);
    }
  }

  if (!api.value || pending.length === 0) return;

  // Inspect visible blocks first so above-the-fold snippets settle immediately.
  pending.sort((a, b) => Number(isInViewport(b.block)) - Number(isInViewport(a.block)));

  let index = 0;
  let consecutiveFaults = 0;
  const CHUNK_SIZE = 8;
  const MAX_CONSECUTIVE_RELOADS = 2;

  const processChunk = async () => {
    if (generation !== scanGeneration || !api.value) return;
    try {
      const activeApi = await ensureLumenWasm(api.value);
      if (generation !== scanGeneration) return;
      api.value = activeApi;
    } catch (reloadErr) {
      console.warn("Failed to ensure WASM runtime:", reloadErr);
      if (generation !== scanGeneration) return;
      wasmFailed.value = true;
      api.value = null;
      scanCodeBlocks();
      return;
    }

    const end = Math.min(index + CHUNK_SIZE, pending.length);
    for (; index < end; index++) {
      if (generation !== scanGeneration || !api.value) return;
      const { block, code } = pending[index];
      if (!block.isConnected) continue;

      let info: InspectInfo;
      try {
        info = inspectSnippet(api.value, code);
      } catch (err) {
        markWasmNeedsReload();
        info = makeThrownInspectInfo(formatThrownWasmError("inspect", err));
      }

      renderInspectedToolbar(block, code, info);

      if (info.thrown) {
        consecutiveFaults += 1;
        if (
          index + 1 < pending.length &&
          consecutiveFaults <= MAX_CONSECUTIVE_RELOADS
        ) {
          try {
            const reloaded = await ensureLumenWasm(api.value);
            if (generation !== scanGeneration) return;
            api.value = reloaded;
          } catch (reloadErr) {
            console.warn("Failed to reload WASM runtime:", reloadErr);
            consecutiveFaults = MAX_CONSECUTIVE_RELOADS + 1;
          }
        }
      } else {
        consecutiveFaults = 0;
      }
    }
    if (generation === scanGeneration && index < pending.length) {
      batchTimer = setTimeout(() => {
        void processChunk();
      }, 0);
    }
  };

  void processChunk();
}

function scheduleScan() {
  if (rescanTimer) clearTimeout(rescanTimer);
  rescanTimer = setTimeout(() => {
    scanCodeBlocks();
  }, 60);
}

watch(
  () => route.path,
  async () => {
    await nextTick();
    scanCodeBlocks();
  },
);

onMounted(async () => {
  await nextTick();
  scanCodeBlocks();

  const isRunnerUiNode = (node: Node): boolean =>
    node instanceof HTMLElement &&
    (node.classList.contains("lumen-code-toolbar") ||
      node.classList.contains("lumen-inline-output"));

  const target = document.getElementById("VPContent") ?? document.body;
  observer = new MutationObserver((mutations) => {
    const relevant = mutations.some((m) => {
      const node = m.target as HTMLElement | null;
      if (!node || typeof node.closest !== "function") return false;
      if (
        node.closest(".wasm-playground") ||
        node.closest(".lumen-code-toolbar") ||
        node.closest(".lumen-inline-output")
      ) {
        return false;
      }
      if (m.type === "childList") {
        const changed = [...m.addedNodes, ...m.removedNodes];
        if (changed.length > 0 && changed.every(isRunnerUiNode)) {
          return false;
        }
      }
      return true;
    });
    if (relevant) {
      scheduleScan();
    }
  });
  observer.observe(target, { childList: true, subtree: true });

  try {
    api.value = await initLumenWasm();
    scanCodeBlocks();
  } catch (err) {
    console.warn("WASM not available:", err);
    wasmFailed.value = true;
    scanCodeBlocks();
  }
});

onUnmounted(() => {
  scanGeneration++;
  if (observer) {
    observer.disconnect();
    observer = null;
  }
  if (rescanTimer) {
    clearTimeout(rescanTimer);
    rescanTimer = null;
  }
  if (batchTimer) {
    clearTimeout(batchTimer);
    batchTimer = null;
  }
});
</script>

<template>
  <span class="lumen-runner-anchor" aria-hidden="true" />
</template>
