import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vitepress";
import { shikiLanguages } from "./shiki-languages";

const WASM_VERSION_FILES = ["lumen_wasm.js", "lumen_wasm_bg.wasm"] as const;

export function computeWasmAssetVersion(wasmDir: string): string {
  const hash = createHash("sha256");
  for (const filename of WASM_VERSION_FILES) {
    const filePath = join(wasmDir, filename);
    if (!existsSync(filePath)) {
      return "";
    }
    let content: Buffer;
    try {
      content = readFileSync(filePath);
    } catch (err) {
      if ((err as NodeJS.ErrnoException).code === "ENOENT") {
        return "";
      }
      throw err;
    }
    hash.update(filename, "utf8");
    hash.update("\0", "utf8");
    hash.update(String(content.byteLength), "utf8");
    hash.update("\0", "utf8");
    hash.update(content);
    hash.update("\0", "utf8");
  }
  return hash.digest("hex").slice(0, 16);
}

// `vitepress dev` serves public/ with revalidation, so it takes no fingerprint:
// one computed at startup would go stale as soon as the WASM is rebuilt.
function resolveWasmAssetVersion(
  wasmDir: string,
  command: "build" | "serve",
): string {
  if (command !== "build") {
    return "";
  }
  const version = computeWasmAssetVersion(wasmDir);
  if (!version) {
    const message =
      "[lumen] docs/public/wasm is missing: WASM asset URLs would be unversioned. Run `npm run build:wasm` first.";
    // A deployed site must never ship unversioned assets; local work may.
    if (process.env.CI) {
      throw new Error(message);
    }
    console.warn(message);
  }
  return version;
}

// VitePress (1.6.4) bug: the outline scroll-spy's throttled scroll handler
// leaves a trailing timer running after the doc page unmounts, which then reads
// `.style` from a null marker ref. The composable is internal to the default
// theme, so it can only be guarded by rewriting it at build time.
const OUTLINE_MODULE_RE = /\/theme-default\/composables\/outline\.js(\?|$)/;
const ACTIVATE_LINK = "function activateLink(hash) {";

export function guardOutlineAfterUnmount(code: string): string {
  if (!code.includes(ACTIVATE_LINK)) {
    throw new Error(
      "[lumen] VitePress outline.js changed: re-check the unmount guard in docs/.vitepress/config.ts.",
    );
  }
  return code.replace(
    ACTIVATE_LINK,
    `${ACTIVATE_LINK}\nif (!container.value || !marker.value) return;`,
  );
}

const configDir = dirname(fileURLToPath(import.meta.url));
const wasmDir = resolve(configDir, "../public/wasm");

// Sidebar entries for pages written by scripts/gen-api-docs.sh.
function generatedApiItems(section: "stdlib" | "packages", prefix: string) {
  const dir = resolve(configDir, "../api", section);
  if (!existsSync(dir)) {
    return [];
  }
  return readdirSync(dir)
    .filter((file) => file.endsWith(".md"))
    .sort()
    .map((file) => file.slice(0, -3))
    .map((name) => ({ text: `${prefix}${name}`, link: `/api/${section}/${name}` }));
}

const repository = process.env.GITHUB_REPOSITORY?.split("/")[1] ?? "lumen";
// DOCS_BASE=/ builds for lumen-lang.com (Cloudflare Pages); GitHub Pages serves /<repo>/.
const base = process.env.DOCS_BASE ?? (process.env.CI ? `/${repository}/` : "/");
const iconHref = `${base}logo.svg`;

export default defineConfig({
  title: "Lumen",
  description:
    "A markdown-native, statically typed language for AI-native systems.",
  base,
  cleanUrls: true,
  lastUpdated: true,
  ignoreDeadLinks: true,
  srcExclude: ["**/CLAUDE.md", "README.md", "CONTRIBUTING.md", "CODE_OF_CONDUCT.md", "LICENSE", "../../CLAUDE.md"],
  head: [
    ["meta", { name: "theme-color", content: "#FF4FA3" }],
    ["link", { rel: "icon", type: "image/svg+xml", href: iconHref }],
    ["link", { rel: "apple-touch-icon", href: iconHref }],
    ["meta", { property: "og:type", content: "website" }],
    ["meta", { property: "og:title", content: "Lumen Language Docs" }],
    [
      "meta",
      {
        property: "og:description",
        content:
          "Documentation for Lumen: language guides, AI-native features, runtime, and CLI reference.",
      },
    ],
  ],
  markdown: {
    languages: shikiLanguages,
  },
  vite: {
    plugins: [
      {
        name: "lumen-outline-unmount-guard",
        enforce: "pre",
        transform: (code, id) =>
          OUTLINE_MODULE_RE.test(id)
            ? { code: guardOutlineAfterUnmount(code), map: null }
            : null,
      },
      {
        name: "lumen-wasm-version",
        config: (_config, { command }) => ({
          define: {
            __LUMEN_WASM_VERSION__: JSON.stringify(
              resolveWasmAssetVersion(wasmDir, command),
            ),
          },
        }),
      },
    ],
    optimizeDeps: {
      exclude: ["/wasm/lumen_wasm.js"],
    },
    assetsInclude: ["**/CLAUDE.md"],
    build: {
      target: "esnext",
    },
    ssr: {
      noExternal: [
        "@codemirror/view",
        "@codemirror/state",
        "@codemirror/language",
        "@codemirror/commands",
        "@codemirror/autocomplete",
        "@codemirror/search",
        "@lezer/highlight",
        "@lezer/lr",
        "@lezer/common",
        "codemirror",
        "crelt",
        "style-mod",
        "w3c-keyname",
      ],
    },
  },
  themeConfig: {
    siteTitle: "Lumen",
    logo: "/logo.svg",
    nav: [
      { text: "Learn", link: "/learn/getting-started" },
      { text: "Tour", link: "/learn/tour" },
      { text: "Language", link: "/reference/overview" },
      { text: "API", link: "/api/builtins" },
      { text: "Stdlib", link: "/api/stdlib/math" },
      { text: "Examples", link: "/examples/hello-world" },
      { text: "Playground", link: "/playground" },
      { text: "GitHub", link: "https://github.com/alliecatowo/lumen" },
    ],
    search: {
      provider: "local",
    },
    socialLinks: [
      { icon: "github", link: "https://github.com/alliecatowo/lumen" },
    ],
    sidebar: {
      "/learn/": [
        {
          text: "Getting Started",
          items: [
            { text: "Introduction", link: "/learn/introduction" },
            { text: "Installation", link: "/learn/installation" },
            { text: "Quick Start", link: "/learn/getting-started" },
            { text: "Language Tour", link: "/learn/tour" },
            { text: "First Program", link: "/learn/first-program" },
          ],
        },
        {
          text: "Tutorial",
          items: [
            { text: "Basics", link: "/learn/tutorial/basics" },
            { text: "Control Flow", link: "/learn/tutorial/control-flow" },
            { text: "Data Structures", link: "/learn/tutorial/data-structures" },
            { text: "Functions", link: "/learn/tutorial/functions" },
            { text: "Pattern Matching", link: "/learn/tutorial/pattern-matching" },
            { text: "Error Handling", link: "/learn/tutorial/error-handling" },
          ],
        },
        {
          text: "AI-Native Tutorial",
          items: [
            { text: "Tools & Grants", link: "/learn/ai-native/tools" },
            { text: "Agents", link: "/learn/ai-native/agents" },
            { text: "Processes", link: "/learn/ai-native/processes" },
            { text: "Pipelines", link: "/learn/ai-native/pipelines" },
            { text: "Orchestration", link: "/learn/ai-native/orchestration" },
          ],
        },
        {
          text: "Advanced",
          items: [
            { text: "Effects System", link: "/learn/advanced/effects" },
            { text: "Async & Futures", link: "/learn/advanced/async" },
            { text: "WASM Deployment", link: "/guide/wasm-browser" },
          ],
        },
      ],
      "/reference/": [
        {
          text: "Language Reference",
          items: [
            { text: "Overview", link: "/reference/overview" },
            { text: "Source Model", link: "/reference/source-model" },
            { text: "Types", link: "/reference/types" },
            { text: "Expressions", link: "/reference/expressions" },
            { text: "Statements", link: "/reference/statements" },
            { text: "Pattern Matching", link: "/reference/patterns" },
            { text: "Declarations", link: "/reference/declarations" },
          ],
        },
        {
          text: "AI Constructs",
          items: [
            { text: "Tools", link: "/reference/tools" },
            { text: "Grants & Policies", link: "/reference/grants" },
          ],
        },
        {
          text: "Directives",
          items: [
            { text: "@strict", link: "/reference/directives/strict" },
            { text: "@deterministic", link: "/reference/directives/deterministic" },
          ],
        },
        {
          text: "Appendix",
          items: [
            { text: "Grammar (EBNF)", link: "/reference/grammar" },
          ],
        },
      ],
      "/api/": [
        {
          text: "Standard Library",
          items: [
            { text: "Builtins", link: "/api/builtins" },
            ...generatedApiItems("stdlib", "std."),
          ],
        },
        {
          text: "Packages",
          items: generatedApiItems("packages", "@alliecatowo/"),
        },
      ],
      "/examples/": [
        {
          text: "Basics",
          items: [
            { text: "Hello World", link: "/examples/hello-world" },
            { text: "Fibonacci", link: "/examples/fibonacci" },
            { text: "Sorting", link: "/examples/sorting" },
          ],
        },
        {
          text: "Programs",
          items: [
            { text: "State Machine", link: "/examples/state_machine" },
            { text: "Data Pipeline", link: "/examples/data_pipeline" },
            { text: "Invoice Agent", link: "/examples/invoice_agent" },
          ],
        },
        {
          text: "AI-Native",
          items: [
            { text: "AI Chat", link: "/examples/ai-chat" },
          ],
        },
      ],
      "/guide/": [
        {
          text: "Guides",
          items: [
            { text: "CLI Reference", link: "/guide/cli" },
            { text: "Editor Support", link: "/guide/editors" },
            { text: "Configuration", link: "/guide/configuration" },
            { text: "Tool Providers", link: "/guide/providers" },
          ],
        },
      ],
    },
    footer: {
      message: "MIT Licensed",
      copyright: "Copyright 2026 Lumen contributors",
    },
    editLink: {
      pattern: "https://github.com/alliecatowo/lumen/edit/main/docs/:path",
      text: "Edit this page on GitHub",
    },
  },
});
