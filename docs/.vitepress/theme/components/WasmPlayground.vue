<script setup lang="ts">
import {
  computed,
  nextTick,
  onMounted,
  onUnmounted,
  ref,
  useId,
  watch,
} from "vue";
import { useData, useRouter, withBase } from "vitepress";
import {
  checkSnippet,
  ensureLumenWasm,
  formatRunOutput,
  formatThrownWasmError,
  initLumenWasm,
  inspectSnippet,
  markWasmNeedsReload,
  runSnippet,
  type InspectInfo,
  type WasmApi,
} from "../lumen-runtime";
import {
  consumePlaygroundHandoff,
  parsePlaygroundHash,
  playgroundHandoff,
  playgroundSource,
  type PlaygroundHandoff,
} from "../playground-state";

// CodeMirror imports
import {
  EditorView,
  highlightActiveLine,
  highlightActiveLineGutter,
  highlightSpecialChars,
  keymap,
  lineNumbers,
} from "@codemirror/view";
import { Compartment, EditorState } from "@codemirror/state";
import {
  defaultKeymap,
  history,
  historyKeymap,
  indentWithTab,
} from "@codemirror/commands";
import { bracketMatching, indentOnInput } from "@codemirror/language";
import { closeBrackets, closeBracketsKeymap } from "@codemirror/autocomplete";
import { highlightSelectionMatches, searchKeymap } from "@codemirror/search";
import {
  getLumenEditorThemeExtensions,
  lumenLanguage,
} from "../codemirror-lumen";

type Example = {
  label: string;
  cell: string;
  source: string;
};

const examples: Record<string, Example> = {
  hello: {
    label: "Hello World",
    cell: "main",
    source: `cell main() -> String
  return "Hello, World!"
end`,
  },
  factorial: {
    label: "Factorial",
    cell: "main",
    source: `cell factorial(n: Int) -> Int
  if n <= 1
    return 1
  end
  return n * factorial(n - 1)
end

cell main() -> Int
  return factorial(6)
end`,
  },
  fibonacci: {
    label: "Fibonacci",
    cell: "main",
    source: `cell fib(n: Int) -> Int
  if n <= 1
    return n
  end
  return fib(n - 1) + fib(n - 2)
end

cell main() -> Int
  return fib(15)
end`,
  },
  pattern: {
    label: "Pattern Matching",
    cell: "main",
    source: `cell classify(n: Int) -> String
  match n
    0 -> return "zero"
    1 -> return "one"
    2 -> return "two"
    _ -> return "many"
  end
end

cell main() -> String
  let results = [classify(0), classify(1), classify(5)]
  return join(results, ", ")
end`,
  },
  records: {
    label: "Records",
    cell: "main",
    source: `record Point
  x: Float
  y: Float
end

cell distance(p1: Point, p2: Point) -> Float
  let dx = p2.x - p1.x
  let dy = p2.y - p1.y
  return (dx * dx + dy * dy) ** 0.5
end

cell main() -> Float
  let a = Point(x: 0.0, y: 0.0)
  let b = Point(x: 3.0, y: 4.0)
  return distance(a, b)
end`,
  },
  error: {
    label: "Error Handling",
    cell: "main",
    source: `cell divide(a: Int, b: Int) -> result[Int, String]
  if b == 0
    return err("Division by zero")
  end
  return ok(a / b)
end

cell main() -> String
  let mut results = []
  for i in 0..=3
    match divide(10, i)
      ok(v) -> results = append(results, "10/{i} = {v}")
      err(e) -> results = append(results, "10/{i}: {e}")
    end
  end
  return join(results, "\\n")
end`,
  },
};

const { isDark } = useData();
const router = useRouter();
const consoleBodyId = `playground-console-body-${useId()}`;

const selectedKey = ref<string | null>("hello");
const sourceCode = ref(examples.hello.source);
const api = ref<WasmApi | null>(null);
const status = ref("Loading WebAssembly runtime...");
const busy = ref(false);
const loading = ref(true);
const output = ref("Click Run to execute the code.");
const outputKind = ref<"neutral" | "ok" | "error">("neutral");
const consoleVisible = ref(true);

const inspectInfo = ref<InspectInfo | null>(null);
const selectedEntry = ref<string | null>("main");
const preferredEntry = ref<string | null>(null);
const originBanner = ref<{ path: string; title: string } | null>(null);

// CodeMirror refs
const editorContainer = ref<HTMLDivElement | null>(null);
let editorView: EditorView | null = null;
const languageCompartment = new Compartment();
const themeCompartment = new Compartment();
let appliedDarkTheme: boolean | null = null;
let darkClassObserver: MutationObserver | null = null;
let inspectTimer: ReturnType<typeof setTimeout> | null = null;

const entryPillText = computed(() => {
  const info = inspectInfo.value;
  if (!info) return "Checking…";
  if (info.thrown) return "Runtime error";
  if (info.kind === "runnable") {
    if (info.mode === "snippet_harness") return "Snippet";
    const entry = selectedEntry.value ?? info.default_entry ?? "main";
    return `Entry: ${entry}()`;
  }
  if (info.kind === "fragment") return "Fragment";
  if (info.kind === "requires_tools") return "CLI · Tools";
  if (info.kind === "requires_imports") return "Multi-file";
  return "Needs fixes";
});

const entryPillTitle = computed(() => {
  const info = inspectInfo.value;
  if (!info) return "Inspecting source code";
  if (info.reason) return info.reason;
  if (info.mode === "snippet_harness") {
    return "Top-level snippet executed by the playground snippet runner";
  }
  if (info.default_entry) {
    return `Entry point: ${info.default_entry}()`;
  }
  return "";
});

function readIsDark(): boolean {
  if (typeof document !== "undefined") {
    return document.documentElement.classList.contains("dark");
  }
  return isDark.value;
}

function syncEditorTheme(dark: boolean) {
  if (!editorView || appliedDarkTheme === dark) return;
  appliedDarkTheme = dark;
  editorView.dispatch({
    effects: themeCompartment.reconfigure(getLumenEditorThemeExtensions(dark)),
  });
}

watch(isDark, (dark) => {
  syncEditorTheme(dark);
});

function createEditorState(doc: string, dark: boolean): EditorState {
  return EditorState.create({
    doc,
    extensions: [
      lineNumbers(),
      highlightActiveLineGutter(),
      highlightActiveLine(),
      highlightSpecialChars(),
      history(),
      indentOnInput(),
      bracketMatching(),
      closeBrackets(),
      highlightSelectionMatches(),
      languageCompartment.of(lumenLanguage),
      themeCompartment.of(getLumenEditorThemeExtensions(dark)),
      keymap.of([
        ...closeBracketsKeymap,
        ...defaultKeymap,
        ...searchKeymap,
        ...historyKeymap,
        indentWithTab,
      ]),
      EditorView.updateListener.of((update) => {
        if (update.docChanged) {
          const nextSource = update.state.doc.toString();
          sourceCode.value = nextSource;
          if (
            selectedKey.value !== null &&
            examples[selectedKey.value]?.source !== nextSource
          ) {
            selectedKey.value = null;
          }
          scheduleInspect();
        }
      }),
    ],
  });
}

function setEditorContent(content: string) {
  if (!editorView) return;
  if (editorView.state.doc.toString() === content) return;
  editorView.dispatch({
    changes: {
      from: 0,
      to: editorView.state.doc.length,
      insert: content,
    },
  });
}

const FAULT_STATUS = "WASM runtime fault — click Run or Check to retry";
const LOAD_FAILED_STATUS = "WASM failed to load — Run or Check to retry";
const INSPECT_FAULT_STATUS = "Runtime error — retry to reload WASM";

function refreshInspection(): InspectInfo | null {
  if (!api.value) return null;
  try {
    const info = inspectSnippet(api.value, sourceCode.value);
    inspectInfo.value = info;

    if (info.thrown) {
      outputKind.value = "error";
      output.value =
        info.reason ??
        "WASM runtime error during inspect. The runtime will reload automatically when you retry.";
      status.value = INSPECT_FAULT_STATUS;
      return info;
    }

    const pref = preferredEntry.value;
    preferredEntry.value = null;

    if (pref && info.entry_cells.includes(pref)) {
      selectedEntry.value = pref;
    } else if (
      selectedEntry.value &&
      info.entry_cells.includes(selectedEntry.value)
    ) {
      // keep current valid selection
    } else {
      selectedEntry.value = info.default_entry;
    }
    return info;
  } catch (error) {
    markWasmNeedsReload();
    inspectInfo.value = null;
    outputKind.value = "error";
    output.value = formatThrownWasmError("inspect", error);
    status.value = INSPECT_FAULT_STATUS;
    return null;
  }
}

function scheduleInspect() {
  if (inspectTimer) clearTimeout(inspectTimer);
  inspectTimer = setTimeout(() => {
    refreshInspection();
  }, 150);
}

function selectExample(key: string) {
  const example = examples[key];
  if (!example) return;
  selectedKey.value = key;
  preferredEntry.value = example.cell;
  originBanner.value = null;
  sourceCode.value = example.source;
  setEditorContent(example.source);
  output.value = `Ready to run "${example.label}"`;
  outputKind.value = "neutral";
  refreshInspection();
}

const mobileExampleValue = computed({
  get: () => selectedKey.value ?? "",
  set: (val: string) => {
    if (val) {
      selectExample(val);
    }
  },
});

function applyHandoff(handoff: PlaygroundHandoff) {
  selectedKey.value = null;
  preferredEntry.value = handoff.entry ?? null;
  sourceCode.value = handoff.source;
  setEditorContent(handoff.source);
  if (
    handoff.originPath &&
    handoff.originPath.startsWith("/") &&
    !handoff.originPath.startsWith("//")
  ) {
    originBanner.value = {
      path: handoff.originPath,
      title: handoff.originTitle || handoff.originPath,
    };
  } else {
    originBanner.value = null;
  }
  output.value = handoff.title
    ? `Loaded "${handoff.title}". Click Run or Check.`
    : "Code loaded from documentation. Click Run or Check.";
  outputKind.value = "neutral";
  consoleVisible.value = true;
  refreshInspection();
}

function goBackToOrigin() {
  if (!originBanner.value) return;
  const href = withBase(originBanner.value.path);
  void router.go(href);
}

watch(playgroundHandoff, (handoff) => {
  if (handoff) {
    playgroundHandoff.value = null;
    applyHandoff(handoff);
  }
});

watch(playgroundSource, (src) => {
  if (src) {
    playgroundSource.value = null;
    applyHandoff({ source: src });
  }
});

function handleHashChange() {
  if (typeof window === "undefined") return;
  const handoff = parsePlaygroundHash(window.location.hash);
  if (handoff) {
    applyHandoff(handoff);
  }
}

async function initWasm() {
  try {
    api.value = await initLumenWasm();
    status.value = `Ready (lumen-wasm v${api.value.version()})`;
    refreshInspection();
  } catch (error) {
    showLoadFailure(error);
  } finally {
    loading.value = false;
  }
}

function showLoadFailure(error: unknown) {
  status.value = LOAD_FAILED_STATUS;
  outputKind.value = "error";
  output.value = String(error);
}

// Returns the runtime to use for Run/Check, loading it again if the first load
// failed or a fault discarded it. Returns null after reporting a load failure.
async function acquireApi(): Promise<WasmApi | null> {
  try {
    const previousApi = api.value;
    const activeApi = await ensureLumenWasm(previousApi);
    api.value = activeApi;
    if (
      activeApi !== previousApi ||
      !status.value.startsWith("Ready (lumen-wasm v")
    ) {
      status.value = `Ready (lumen-wasm v${activeApi.version()})`;
    }
    return activeApi;
  } catch (error) {
    showLoadFailure(error);
    return null;
  }
}

async function runCheck() {
  if (loading.value || busy.value) return;
  busy.value = true;
  consoleVisible.value = true;
  try {
    const activeApi = await acquireApi();
    if (!activeApi) return;

    const res = checkSnippet(activeApi, sourceCode.value);
    if (res.thrown) {
      outputKind.value = "error";
      output.value =
        res.error ??
        "WASM runtime error during check. The runtime will reload automatically when you retry.";
      status.value = FAULT_STATUS;
      return;
    }

    const info = refreshInspection();
    if (!info) return;
    if (info.thrown) {
      outputKind.value = "error";
      output.value =
        info.reason ??
        "WASM runtime error during inspect. The runtime will reload automatically when you retry.";
      status.value = FAULT_STATUS;
      return;
    }

    if (res.error) {
      outputKind.value = "error";
      output.value = res.error;
      return;
    }
    outputKind.value = "ok";
    if (info?.kind === "runnable" && info.mode === "entry_cell") {
      const cells = info.entry_cells.map((c) => `${c}()`).join(", ");
      output.value = `Type-check OK — runnable entry cell(s): ${cells}`;
    } else if (info?.kind === "runnable" && info.mode === "snippet_harness") {
      output.value = "Type-check OK — runnable snippet";
    } else if (info?.reason) {
      output.value = `Type-check OK — ${info.reason}`;
    } else {
      output.value = "Type-check OK";
    }
  } catch (error) {
    markWasmNeedsReload();
    outputKind.value = "error";
    output.value = formatThrownWasmError("check", error);
    status.value = FAULT_STATUS;
  } finally {
    busy.value = false;
  }
}

async function runProgram() {
  if (loading.value || busy.value) return;
  busy.value = true;
  consoleVisible.value = true;
  try {
    const activeApi = await acquireApi();
    if (!activeApi) return;

    const info = refreshInspection();
    if (!info) return;

    if (info.thrown) {
      outputKind.value = "error";
      output.value =
        info.reason ??
        "WASM runtime error during inspect. The runtime will reload automatically when you retry.";
      status.value = FAULT_STATUS;
      return;
    }

    if (info.kind !== "runnable") {
      outputKind.value = "error";
      output.value =
        info.reason ??
        "This snippet cannot be executed directly. Add a cell main() or inspect the diagnostics with Check.";
      return;
    }

    const targetEntry =
      info.mode === "snippet_harness"
        ? info.default_entry
        : selectedEntry.value ?? info.default_entry;

    const res = runSnippet(activeApi, sourceCode.value, targetEntry);
    if (res.thrown) {
      outputKind.value = "error";
      output.value =
        res.error ??
        "WASM runtime error during run_snippet. The runtime will reload automatically when you retry.";
      status.value = FAULT_STATUS;
      return;
    }

    if (res.error) {
      outputKind.value = "error";
      output.value = res.error;
      return;
    }

    outputKind.value = "ok";
    const text = formatRunOutput(res, info);
    if (
      info.mode === "entry_cell" &&
      res.entry &&
      res.entry !== "main" &&
      info.entry_cells.length > 1
    ) {
      output.value = text.includes("\n")
        ? `${res.entry}() =>\n${text}`
        : `${res.entry}() => ${text}`;
    } else {
      output.value = text;
    }
  } catch (error) {
    markWasmNeedsReload();
    outputKind.value = "error";
    output.value = formatThrownWasmError("run_snippet", error);
    status.value = FAULT_STATUS;
  } finally {
    busy.value = false;
  }
}

onMounted(async () => {
  const initialHandoff = consumePlaygroundHandoff();

  await nextTick();
  if (editorContainer.value) {
    appliedDarkTheme = readIsDark();
    editorView = new EditorView({
      state: createEditorState(sourceCode.value, appliedDarkTheme),
      parent: editorContainer.value,
    });
  }

  if (initialHandoff) {
    applyHandoff(initialHandoff);
  }

  if (typeof window !== "undefined") {
    window.addEventListener("hashchange", handleHashChange);
  }

  if (typeof document !== "undefined" && typeof MutationObserver !== "undefined") {
    darkClassObserver = new MutationObserver(() => {
      syncEditorTheme(document.documentElement.classList.contains("dark"));
    });
    darkClassObserver.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["class"],
    });
  }

  void initWasm();
});

onUnmounted(() => {
  if (inspectTimer) {
    clearTimeout(inspectTimer);
    inspectTimer = null;
  }
  if (darkClassObserver) {
    darkClassObserver.disconnect();
    darkClassObserver = null;
  }
  if (typeof window !== "undefined") {
    window.removeEventListener("hashchange", handleHashChange);
  }
  if (editorView) {
    editorView.destroy();
    editorView = null;
  }
});
</script>

<template>
  <div class="playground-wrapper">
    <section class="wasm-playground">
      <!-- Sidebar: Files & Examples (desktop) -->
      <aside class="playground-sidebar">
        <div class="sidebar-section">
          <h3 class="sidebar-title">
            <svg
              aria-hidden="true"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="2"
              width="14"
              height="14"
            >
              <path
                d="M13 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V9z"
              />
              <polyline points="13 2 13 9 20 9" />
            </svg>
            Explorer
          </h3>
          <div class="file-list">
            <div class="file-item active">
              <span class="file-icon" aria-hidden="true">M</span>
              main.lm.md
            </div>
          </div>
        </div>

        <div class="sidebar-section">
          <h3 class="sidebar-title">
            <svg
              aria-hidden="true"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="2"
              width="14"
              height="14"
            >
              <polygon
                points="12 2 15.09 8.26 22 9.27 17 14.14 18.18 21.02 12 17.77 5.82 21.02 7 14.14 2 9.27 8.91 8.26 12 2"
              />
            </svg>
            Examples
          </h3>
          <div class="example-list">
            <button
              v-for="(example, key) in examples"
              :key="key"
              type="button"
              :class="['example-item', { active: selectedKey === key }]"
              :aria-pressed="selectedKey === key"
              @click="selectExample(String(key))"
            >
              {{ example.label }}
            </button>
          </div>
        </div>
      </aside>

      <!-- Main Content: Editor and Toolbar -->
      <main class="playground-main">
        <div v-if="originBanner" class="origin-banner">
          <span class="origin-text">
            Loaded from
            <a
              class="origin-link"
              :href="withBase(originBanner.path)"
              @click.prevent="goBackToOrigin"
            >
              {{ originBanner.title }}
            </a>
          </span>
          <button
            type="button"
            class="origin-dismiss"
            aria-label="Dismiss origin notice"
            @click="originBanner = null"
          >
            ×
          </button>
        </div>

        <div class="mobile-example-bar">
          <label class="mobile-example-label" for="mobile-example-select">
            Example
          </label>
          <select
            id="mobile-example-select"
            v-model="mobileExampleValue"
            class="mobile-example-select"
            aria-label="Choose example"
          >
            <option value="" disabled>Custom snippet…</option>
            <option
              v-for="(example, key) in examples"
              :key="key"
              :value="key"
            >
              {{ example.label }}
            </option>
          </select>
        </div>

        <header class="playground-toolbar">
          <div class="toolbar-left">
            <div class="tabs">
              <div class="tab active">main.lm.md</div>
            </div>
            <div
              v-if="inspectInfo && inspectInfo.entry_cells.length > 1"
              class="entry-picker"
            >
              <label class="entry-picker-label" for="entry-cell-select">
                Entry
              </label>
              <select
                id="entry-cell-select"
                v-model="selectedEntry"
                class="entry-select"
                aria-label="Entry cell"
              >
                <option
                  v-for="cell in inspectInfo.entry_cells"
                  :key="cell"
                  :value="cell"
                >
                  {{ cell }}()
                </option>
              </select>
            </div>
            <span
              v-else
              class="entry-pill"
              :class="inspectInfo?.kind === 'runnable' ? 'runnable' : 'muted'"
              :title="entryPillTitle"
            >
              {{ entryPillText }}
            </span>
          </div>

          <div class="toolbar-right">
            <div
              class="status-indicator"
              :class="outputKind"
              role="status"
              aria-live="polite"
            >
              <span class="pulse" aria-hidden="true"></span>
              <span class="status-text" :title="status">{{ status }}</span>
            </div>
            <div class="actions">
              <button
                type="button"
                :disabled="busy || loading"
                @click="runCheck"
                class="btn btn-ghost"
                title="Type-check code"
              >
                <svg
                  aria-hidden="true"
                  viewBox="0 0 24 24"
                  fill="none"
                  stroke="currentColor"
                  stroke-width="2"
                  width="16"
                  height="16"
                >
                  <path d="M9 12l2 2 4-4" />
                  <circle cx="12" cy="12" r="10" />
                </svg>
                Check
              </button>
              <button
                type="button"
                :disabled="busy || loading"
                @click="runProgram"
                class="btn btn-primary"
                title="Execute program"
              >
                <svg
                  aria-hidden="true"
                  viewBox="0 0 24 24"
                  fill="currentColor"
                  width="16"
                  height="16"
                >
                  <path d="M8 5v14l11-7z" />
                </svg>
                Run
              </button>
            </div>
          </div>
        </header>

        <div class="editor-container">
          <div ref="editorContainer" class="code-editor" />
        </div>

        <!-- Terminal Output -->
        <footer
          class="playground-console"
          :class="{ collapsed: !consoleVisible }"
        >
          <div class="console-header">
            <button
              type="button"
              class="console-toggle"
              :aria-expanded="consoleVisible"
              :aria-controls="consoleBodyId"
              @click="consoleVisible = !consoleVisible"
            >
              <svg
                class="console-chevron"
                :class="{ 'is-open': consoleVisible }"
                aria-hidden="true"
                viewBox="0 0 24 24"
                fill="none"
                stroke="currentColor"
                stroke-width="2"
                width="14"
                height="14"
              >
                <polyline points="9 18 15 12 9 6" />
              </svg>
              <svg
                aria-hidden="true"
                viewBox="0 0 24 24"
                fill="none"
                stroke="currentColor"
                stroke-width="2"
                width="14"
                height="14"
              >
                <polyline points="4 17 10 11 4 5" />
                <line x1="12" y1="19" x2="20" y2="19" />
              </svg>
              <span>Terminal</span>
            </button>
            <div class="console-controls">
              <span :class="['status-badge', outputKind]">{{
                outputKind
              }}</span>
              <button
                type="button"
                class="btn-icon"
                aria-label="Clear terminal output"
                @click="output = ''"
              >
                <svg
                  aria-hidden="true"
                  viewBox="0 0 24 24"
                  fill="none"
                  stroke="currentColor"
                  stroke-width="2"
                  width="14"
                  height="14"
                >
                  <path
                    d="M3 6h18M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"
                  />
                </svg>
              </button>
            </div>
          </div>
          <div :id="consoleBodyId" v-show="consoleVisible" class="console-body">
            <pre :class="['output', outputKind]">{{ output }}</pre>
          </div>
        </footer>
      </main>
    </section>
  </div>
</template>

<style scoped>
/* Full-screen experience layout */
.playground-wrapper {
  max-width: 1400px;
  margin: 2.5rem auto;
  padding: 0 2rem;
}

.wasm-playground {
  display: flex;
  height: 75vh;
  min-height: 600px;
  background: var(--vp-c-bg-soft);
  border: 1px solid var(--vp-c-divider);
  border-radius: 16px;
  overflow: hidden;
  box-shadow: var(--lumen-playground-shadow);
  backdrop-filter: blur(8px);
}

/* Sidebar Styling */
.playground-sidebar {
  width: 240px;
  background: var(--vp-c-bg-alt);
  border-right: 1px solid var(--vp-c-divider);
  display: flex;
  flex-direction: column;
  padding: 1rem 0;
  flex-shrink: 0;
}

.sidebar-section {
  margin-bottom: 1.5rem;
}

.sidebar-title {
  font-size: 11px;
  font-weight: 700;
  text-transform: uppercase;
  color: var(--lumen-muted-text);
  padding: 0 1.25rem;
  margin-bottom: 0.75rem;
  display: flex;
  align-items: center;
  gap: 8px;
  letter-spacing: 0.05em;
}

.file-list,
.example-list {
  display: flex;
  flex-direction: column;
}

.file-item,
.example-item {
  padding: 0.5rem 1.25rem;
  font-size: 13px;
  text-align: left;
  border: none;
  background: transparent;
  color: var(--vp-c-text-1);
  display: flex;
  align-items: center;
  gap: 10px;
  transition: background-color 0.2s, color 0.2s;
}

.file-item {
  cursor: default;
}

.example-item {
  cursor: pointer;
}

.example-item:hover {
  background: var(--vp-c-brand-soft);
  color: var(--vp-c-text-1);
}

.file-item.active,
.example-item.active {
  background: var(--vp-c-brand-soft);
  color: var(--lumen-try-btn-text);
  border-left: 2px solid var(--vp-c-brand-1);
  font-weight: 600;
}

.file-icon {
  width: 16px;
  height: 16px;
  background: var(--play-button-bg);
  color: var(--play-button-text);
  border-radius: 4px;
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 10px;
  font-weight: 800;
}

/* Main Area */
.playground-main {
  flex: 1;
  display: flex;
  flex-direction: column;
  background: var(--vp-c-bg);
  min-width: 0;
}

.origin-banner {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 6px 12px;
  background: var(--vp-c-brand-soft);
  border-bottom: 1px solid var(--lumen-try-btn-border);
  font-size: 12px;
  color: var(--vp-c-text-1);
}

.origin-text {
  min-width: 0;
  overflow-wrap: anywhere;
}

.origin-link {
  color: var(--vp-c-brand-1);
  font-weight: 600;
  text-decoration: underline;
  border-radius: 4px;
}

.origin-dismiss {
  background: transparent;
  border: none;
  border-radius: 4px;
  color: var(--vp-c-text-1);
  cursor: pointer;
  font-size: 16px;
  line-height: 1;
  padding: 2px 6px;
  flex-shrink: 0;
}

.mobile-example-bar {
  display: none;
  align-items: center;
  gap: 8px;
  padding: 8px 12px;
  background: var(--vp-c-bg-alt);
  border-bottom: 1px solid var(--vp-c-divider);
}

.mobile-example-label {
  font-size: 11px;
  font-weight: 700;
  text-transform: uppercase;
  letter-spacing: 0.04em;
  color: var(--lumen-muted-text);
}

.mobile-example-select {
  flex: 1;
  min-width: 0;
  min-height: 36px;
  padding: 4px 10px;
  border-radius: 6px;
  border: 1px solid var(--vp-c-divider);
  background: var(--vp-c-bg);
  color: var(--vp-c-text-1);
  font-size: 13px;
}

.playground-toolbar {
  min-height: 48px;
  display: flex;
  flex-wrap: wrap;
  justify-content: space-between;
  align-items: center;
  gap: 8px 12px;
  padding: 8px 12px;
  background: var(--vp-c-bg-alt);
  border-bottom: 1px solid var(--vp-c-divider);
}

.toolbar-left {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 10px;
  min-width: 0;
}

.tab.active {
  font-size: 13px;
  font-weight: 600;
  color: var(--vp-c-text-1);
}

.entry-picker {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.entry-picker-label {
  font-size: 11px;
  font-weight: 700;
  text-transform: uppercase;
  color: var(--lumen-muted-text);
}

.entry-select {
  padding: 3px 8px;
  border-radius: 6px;
  border: 1px solid var(--lumen-try-btn-border);
  background: var(--vp-c-bg);
  color: var(--vp-c-text-1);
  font-family: var(--vp-font-family-mono);
  font-size: 12px;
  min-height: 28px;
}

.entry-pill {
  display: inline-flex;
  align-items: center;
  padding: 2px 8px;
  border-radius: 999px;
  font-size: 11px;
  font-weight: 600;
  font-family: var(--vp-font-family-mono);
  border: 1px solid var(--vp-c-divider);
}

.entry-pill.runnable {
  color: var(--lumen-status-ok);
  background: rgba(16, 185, 129, 0.1);
  border-color: rgba(16, 185, 129, 0.35);
}

.entry-pill.muted {
  color: var(--vp-c-text-1);
  background: var(--vp-c-bg);
}

.toolbar-right {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  justify-content: flex-end;
  gap: 8px 14px;
  min-width: 0;
  max-width: 100%;
}

.status-indicator {
  font-size: 12px;
  line-height: 1.4;
  color: var(--lumen-status-neutral);
  display: flex;
  align-items: flex-start;
  gap: 8px;
  min-width: 0;
  max-width: 100%;
  flex: 0 1 auto;
}

.status-text {
  white-space: normal;
  overflow-wrap: anywhere;
  word-break: break-word;
  overflow: visible;
  text-overflow: clip;
  max-width: none;
}

.status-indicator.ok {
  color: var(--lumen-status-ok);
}

.status-indicator.error {
  color: var(--lumen-status-error);
}

.pulse {
  width: 6px;
  height: 6px;
  margin-top: 5px;
  flex-shrink: 0;
  border-radius: 50%;
  background: currentColor;
  box-shadow: 0 0 0 rgba(194, 24, 106, 0.35);
  animation: pulse 2s infinite;
}

@keyframes pulse {
  0% {
    transform: scale(0.95);
    box-shadow: 0 0 0 0 rgba(194, 24, 106, 0.35);
  }
  70% {
    transform: scale(1);
    box-shadow: 0 0 0 6px rgba(194, 24, 106, 0);
  }
  100% {
    transform: scale(0.95);
    box-shadow: 0 0 0 0 rgba(194, 24, 106, 0);
  }
}

.actions {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  flex-shrink: 0;
}

.btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  padding: 6px 14px;
  border-radius: 8px;
  font-size: 13px;
  font-weight: 600;
  cursor: pointer;
  transition: background-color 0.2s ease, border-color 0.2s ease,
    color 0.2s ease, transform 0.2s ease, box-shadow 0.2s ease;
}

.btn:disabled {
  opacity: 0.55;
  cursor: not-allowed;
}

.btn-primary {
  background: var(--play-button-bg);
  color: var(--play-button-text);
  border: 1px solid transparent;
  box-shadow: 0 4px 12px rgba(194, 24, 106, 0.28);
}

.btn-primary:hover:not(:disabled) {
  background: var(--play-button-bg-hover);
  transform: translateY(-1px);
  box-shadow: 0 6px 16px rgba(194, 24, 106, 0.36);
}

.btn-ghost {
  background: var(--vp-c-bg);
  color: var(--vp-c-text-1);
  border: 1px solid var(--vp-c-divider);
}

.btn-ghost:hover:not(:disabled) {
  background: var(--vp-c-brand-soft);
  border-color: var(--vp-c-brand-1);
  color: var(--lumen-try-btn-text);
}

.example-item:focus-visible,
.origin-link:focus-visible,
.origin-dismiss:focus-visible,
.mobile-example-select:focus-visible,
.entry-select:focus-visible,
.btn:focus-visible,
.console-toggle:focus-visible,
.btn-icon:focus-visible {
  outline: 2px solid var(--lumen-focus-ring);
  outline-offset: 2px;
}

.example-item:focus-visible {
  outline-offset: -2px;
}

.editor-container {
  flex: 1;
  min-height: 220px;
  position: relative;
  overflow: hidden;
}

.code-editor {
  height: 100%;
}

.code-editor :deep(.cm-editor) {
  height: 100%;
}

/* Console Styling */
.playground-console {
  height: 200px;
  background: var(--vp-c-bg-alt);
  border-top: 1px solid var(--vp-c-divider);
  display: flex;
  flex-direction: column;
  transition: height 0.25s ease;
}

.playground-console.collapsed {
  height: auto;
}

.console-header {
  min-height: 40px;
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 8px;
  padding: 4px 12px 4px 8px;
}

.console-toggle {
  flex: 1;
  min-width: 0;
  padding: 4px 8px;
  border: none;
  border-radius: 6px;
  background: transparent;
  font-size: 11px;
  font-weight: 700;
  text-transform: uppercase;
  letter-spacing: 0.04em;
  color: var(--lumen-muted-text);
  display: flex;
  align-items: center;
  gap: 8px;
  text-align: left;
  cursor: pointer;
  transition: background-color 0.15s ease, color 0.15s ease;
}

.console-toggle:hover {
  background: var(--vp-c-brand-soft);
  color: var(--vp-c-text-1);
}

.console-chevron {
  flex-shrink: 0;
  transition: transform 0.2s ease;
}

.console-chevron.is-open {
  transform: rotate(90deg);
}

.console-controls {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-shrink: 0;
}

.status-badge {
  font-size: 10px;
  text-transform: uppercase;
  font-weight: 700;
  color: var(--lumen-muted-text);
}

.status-badge.ok {
  color: var(--lumen-status-ok);
}

.status-badge.error {
  color: var(--lumen-status-error);
}

.btn-icon {
  background: transparent;
  border: none;
  border-radius: 6px;
  color: var(--lumen-muted-text);
  cursor: pointer;
  padding: 4px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
}

.btn-icon:hover {
  background: var(--vp-c-brand-soft);
  color: var(--vp-c-text-1);
}

.console-body {
  flex: 1;
  background: var(--lumen-console-bg);
  border: 1px solid var(--vp-c-divider);
  margin: 0 12px 12px;
  border-radius: 8px;
  overflow: auto;
}

.output {
  margin: 0;
  padding: 12px;
  font-family: var(--vp-font-family-mono);
  font-size: 13px;
  line-height: 1.6;
  color: var(--lumen-console-text);
  white-space: pre-wrap;
  word-break: break-word;
}

.output.error {
  color: var(--lumen-console-error);
}

.output.ok {
  color: var(--lumen-console-ok);
}

/* Responsive adjustments */
@media (max-width: 900px) {
  .playground-wrapper {
    margin: 1.5rem 0;
    padding: 0 1rem;
  }

  .playground-sidebar {
    display: none;
  }

  .mobile-example-bar {
    display: flex;
  }
}

@media (max-width: 640px) {
  .playground-wrapper {
    margin: 1rem 0;
    padding: 0 0.75rem;
  }

  .wasm-playground {
    height: auto;
    min-height: 520px;
    border-radius: 12px;
  }

  .playground-toolbar {
    align-items: stretch;
  }

  .toolbar-right {
    width: 100%;
    flex-direction: column;
    align-items: stretch;
    justify-content: flex-start;
    gap: 8px;
  }

  .status-indicator {
    width: 100%;
  }

  .actions {
    width: 100%;
    justify-content: flex-end;
  }

  .btn {
    min-height: 36px;
    padding: 6px 12px;
  }

  .editor-container {
    height: 250px;
    min-height: 240px;
  }

  .playground-console {
    height: 170px;
  }

  .playground-console.collapsed {
    height: auto;
  }
}
</style>
