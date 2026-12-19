import * as fs from "fs";
import {
  workspace,
  ExtensionContext,
  commands,
  debug,
  DebugAdapterExecutable,
  DebugConfiguration,
  window,
  tasks,
  Task,
  TaskScope,
  ProcessExecution,
  TaskRevealKind,
  TaskPanelKind,
  TextDocument,
  Terminal,
} from "vscode";
import {
  LanguageClient,
  LanguageClientOptions,
  ServerOptions,
} from "vscode-languageclient/node";

let client: LanguageClient | undefined;
let terminal: Terminal | undefined;

/** Non-empty trimmed string setting, or undefined when the user has not set it. */
function stringSetting(name: string): string | undefined {
  const value = workspace.getConfiguration("lumen").get<string>(name);
  return value && value.trim() ? value.trim() : undefined;
}

function getLumenPath(): string {
  return stringSetting("executablePath") || stringSetting("binPath") || "lumen";
}

function isLumenDocument(document: TextDocument): boolean {
  const path = document.uri.fsPath;
  return (
    document.languageId === "lumen" ||
    path.endsWith(".lumen") ||
    (document.languageId === "markdown" && path.endsWith(".lm.md"))
  );
}

/**
 * Run `lumen <args> <file>` as a task. The command and its arguments are passed
 * to the process directly (no shell), so file names containing quotes, `$()` or
 * backticks cannot inject commands.
 */
function runLumenCommand(args: string[]) {
  const editor = window.activeTextEditor;
  if (!editor) {
    window.showErrorMessage("No active file");
    return;
  }
  if (!isLumenDocument(editor.document)) {
    window.showErrorMessage("Not a Lumen file");
    return;
  }
  if (!workspace.isTrusted) {
    window.showWarningMessage("Lumen commands run code and are disabled in untrusted workspaces.");
    return;
  }

  const task = new Task(
    { type: "lumen", command: args[0] },
    TaskScope.Workspace,
    `lumen ${args[0]}`,
    "lumen",
    new ProcessExecution(getLumenPath(), [...args, editor.document.uri.fsPath])
  );
  task.presentationOptions = {
    reveal: TaskRevealKind.Always,
    panel: TaskPanelKind.Shared,
    clear: true,
  };
  tasks.executeTask(task);
}

function openRepl() {
  if (!workspace.isTrusted) {
    window.showWarningMessage("The Lumen REPL is disabled in untrusted workspaces.");
    return;
  }
  terminal?.dispose();
  terminal = window.createTerminal({
    name: "Lumen REPL",
    shellPath: getLumenPath(),
    shellArgs: ["repl"],
  });
  terminal.show();
}

/**
 * Debugging: `lumen dap` is the adapter. With no launch.json, F5 debugs the
 * active Lumen file.
 */
function registerDebugger(context: ExtensionContext) {
  context.subscriptions.push(
    debug.registerDebugConfigurationProvider("lumen", {
      resolveDebugConfiguration(_folder, config: DebugConfiguration) {
        if (!workspace.isTrusted) {
          window.showWarningMessage("Debugging runs code and is disabled in untrusted workspaces.");
          return undefined;
        }
        if (!config.type && !config.request) {
          const document = window.activeTextEditor?.document;
          if (!document || !isLumenDocument(document)) {
            window.showErrorMessage("Open a Lumen file to debug it.");
            return undefined;
          }
          return {
            type: "lumen",
            request: "launch",
            name: "Debug Lumen file",
            program: document.uri.fsPath,
          };
        }
        return { program: "${file}", ...config };
      },
    }),
    debug.registerDebugAdapterDescriptorFactory("lumen", {
      createDebugAdapterDescriptor: () =>
        new DebugAdapterExecutable(getLumenPath(), ["dap"]),
    })
  );
}

/**
 * Language server: an explicitly configured `lumen.lspPath` wins, then the
 * binary bundled in the platform VSIX, then `lumen-lsp` on PATH.
 */
function resolveServerPath(context: ExtensionContext): string {
  const configured = stringSetting("lspPath");
  if (configured) {
    return configured;
  }
  const binaryName = process.platform === "win32" ? "lumen-lsp.exe" : "lumen-lsp";
  const bundled = context.asAbsolutePath(`server/${binaryName}`);
  if (fs.existsSync(bundled)) {
    return bundled;
  }
  return "lumen-lsp";
}

// ── Lumen syntax highlighter for markdown preview ──

const CONTROL_KEYWORDS = new Set([
  "cell", "end", "let", "if", "else", "for", "in", "match", "return",
  "break", "continue", "while", "loop", "when", "fn", "async", "await",
  "try", "catch", "halt", "yield", "with", "then", "as", "mut", "self",
  "spawn", "finally",
]);

const DECL_KEYWORDS = new Set([
  "record", "enum", "use", "tool", "grant", "bind", "effect", "handler",
  "handle", "agent", "pipeline", "orchestration", "machine", "memory",
  "guardrail", "eval", "pattern", "process", "trait", "impl", "type",
  "const", "import", "from", "pub", "mod", "macro", "extern", "union",
  "state", "transition", "stage", "to",
]);

const DECL_WITH_TYPE = new Set([
  "record", "enum", "process", "trait", "impl", "type", "const",
  "import", "from", "pub", "mod", "macro", "extern", "union",
]);

const AI_KEYWORDS = new Set([
  "role", "expect", "schema", "emit", "parallel", "race", "vote",
  "select", "timeout", "observe", "approve", "checkpoint", "escalate",
  "comptime", "where", "step", "guard",
]);

const LOGICAL_OPERATORS = new Set(["and", "or", "not", "is"]);
const CONSTANTS = new Set(["true", "false", "null"]);
const BUILTIN_TYPES = new Set([
  "Int", "Float", "String", "Bool", "Bytes", "Json", "Null", "Any", "Void",
  "list", "map", "set", "tuple", "result", "int", "float", "string",
  "bool", "bytes", "json", "ok", "err",
]);

function escapeHtml(text: string): string {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

function highlightLumen(code: string): string {
  const lines = code.split("\n");
  const result: string[] = [];

  for (const line of lines) {
    // Handle role blocks: role (system|user|assistant): rest of line is string
    const roleMatch = line.match(/^(\s*)(role)\s+(system|user|assistant)\s*:\s*(.*)/);
    if (roleMatch) {
      const [, indent, keyword, roleName, content] = roleMatch;
      result.push(
        `${escapeHtml(indent)}<span class="lm-ai">${keyword}</span> <span class="lm-role-name">${roleName}</span>: ${highlightRoleContent(content)}`
      );
      continue;
    }

    result.push(highlightLine(line));
  }

  return result.join("\n");
}

function highlightRoleContent(content: string): string {
  let out = "";
  let i = 0;
  while (i < content.length) {
    if (content[i] === "{") {
      let j = i + 1;
      while (j < content.length && content[j] !== "}") { j++; }
      const inner = content.slice(i + 1, j);
      out += `<span class="lm-interp">{${escapeHtml(inner)}}</span>`;
      i = j + 1;
    } else {
      let j = i;
      while (j < content.length && content[j] !== "{") { j++; }
      out += `<span class="lm-role-text">${escapeHtml(content.slice(i, j))}</span>`;
      i = j;
    }
  }
  return out;
}

function highlightLine(line: string): string {
  let highlighted = "";
  let i = 0;
  let prevWord = "";

  while (i < line.length) {
    // Comments
    if (line[i] === "#") {
      highlighted += `<span class="lm-comment">${escapeHtml(line.slice(i))}</span>`;
      break;
    }

    // Directives
    if (line[i] === "@" && i + 1 < line.length && /[a-zA-Z]/.test(line[i + 1])) {
      let j = i + 1;
      while (j < line.length && /[a-zA-Z0-9_]/.test(line[j])) { j++; }
      highlighted += `<span class="lm-directive">${escapeHtml(line.slice(i, j))}</span>`;
      i = j;
      continue;
    }

    // Strings
    if (line[i] === '"') {
      let j = i + 1;
      let str = '"';
      while (j < line.length && line[j] !== '"') {
        if (line[j] === "\\") {
          str += line[j] + (line[j + 1] || "");
          j += 2;
          continue;
        }
        if (line[j] === "{") {
          // String interpolation
          highlighted += `<span class="lm-string">${escapeHtml(str)}</span>`;
          str = "";
          let k = j + 1;
          while (k < line.length && line[k] !== "}") { k++; }
          highlighted += `<span class="lm-interp">{${escapeHtml(line.slice(j + 1, k))}}</span>`;
          j = k + 1;
          continue;
        }
        str += line[j];
        j++;
      }
      str += '"';
      j = Math.min(j + 1, line.length);
      highlighted += `<span class="lm-string">${escapeHtml(str)}</span>`;
      i = j;
      continue;
    }

    // Numbers
    if (/[0-9]/.test(line[i]) && (i === 0 || /[\s(,\[=<>+\-*/%!:]/.test(line[i - 1]))) {
      let j = i;
      if (line.slice(i, i + 2) === "0x") {
        j = i + 2;
        while (j < line.length && /[0-9a-fA-F_]/.test(line[j])) { j++; }
      } else if (line.slice(i, i + 2) === "0b") {
        j = i + 2;
        while (j < line.length && /[01_]/.test(line[j])) { j++; }
      } else {
        while (j < line.length && /[0-9_.]/.test(line[j])) { j++; }
      }
      highlighted += `<span class="lm-number">${escapeHtml(line.slice(i, j))}</span>`;
      i = j;
      continue;
    }

    // Property access: .name (not followed by `(`)
    if (line[i] === "." && i + 1 < line.length && /[a-z_]/.test(line[i + 1])) {
      let j = i + 1;
      while (j < line.length && /[a-zA-Z0-9_]/.test(line[j])) { j++; }
      const name = line.slice(i + 1, j);
      // Check if followed by ( => method call
      let k = j;
      while (k < line.length && line[k] === " ") { k++; }
      if (k < line.length && line[k] === "(") {
        highlighted += `.<span class="lm-method">${escapeHtml(name)}</span>`;
      } else {
        highlighted += `.<span class="lm-property">${escapeHtml(name)}</span>`;
      }
      i = j;
      continue;
    }

    // Words (keywords, types, identifiers)
    if (/[a-zA-Z_]/.test(line[i])) {
      let j = i;
      while (j < line.length && /[a-zA-Z0-9_]/.test(line[j])) { j++; }
      const word = line.slice(i, j);

      // Look ahead for `(` to detect function/constructor calls
      let k = j;
      while (k < line.length && line[k] === " ") { k++; }
      const followedByParen = k < line.length && line[k] === "(";

      // Look ahead for `:` to detect named params
      let m = j;
      while (m < line.length && line[m] === " ") { m++; }
      const followedByColon = m < line.length && line[m] === ":";

      if (CONTROL_KEYWORDS.has(word)) {
        // Special handling: cell followed by name
        if (word === "cell") {
          highlighted += `<span class="lm-keyword">${word}</span>`;
          // Look ahead for function name
          let n = j;
          while (n < line.length && line[n] === " ") { n++; }
          if (n < line.length && /[a-zA-Z_]/.test(line[n])) {
            let p = n;
            while (p < line.length && /[a-zA-Z0-9_]/.test(line[p])) { p++; }
            const funcName = line.slice(n, p);
            if (!CONTROL_KEYWORDS.has(funcName) && !DECL_KEYWORDS.has(funcName)) {
              highlighted += escapeHtml(line.slice(j, n));
              highlighted += `<span class="lm-func-def">${escapeHtml(funcName)}</span>`;
              i = p;
              prevWord = funcName;
              continue;
            }
          }
        } else if (word === "let") {
          highlighted += `<span class="lm-keyword">${word}</span>`;
          // Look ahead for variable name
          let n = j;
          while (n < line.length && line[n] === " ") { n++; }
          // Handle `mut`
          if (line.slice(n, n + 3) === "mut" && (n + 3 >= line.length || /\s/.test(line[n + 3]))) {
            highlighted += escapeHtml(line.slice(j, n));
            highlighted += `<span class="lm-keyword">mut</span>`;
            let q = n + 3;
            while (q < line.length && line[q] === " ") { q++; }
            if (q < line.length && /[a-zA-Z_]/.test(line[q])) {
              let p = q;
              while (p < line.length && /[a-zA-Z0-9_]/.test(line[p])) { p++; }
              highlighted += escapeHtml(line.slice(n + 3, q));
              highlighted += `<span class="lm-var-decl">${escapeHtml(line.slice(q, p))}</span>`;
              i = p;
              prevWord = word;
              continue;
            }
            i = n + 3;
            prevWord = word;
            continue;
          }
          if (n < line.length && /[a-zA-Z_]/.test(line[n])) {
            let p = n;
            while (p < line.length && /[a-zA-Z0-9_]/.test(line[p])) { p++; }
            highlighted += escapeHtml(line.slice(j, n));
            highlighted += `<span class="lm-var-decl">${escapeHtml(line.slice(n, p))}</span>`;
            i = p;
            prevWord = word;
            continue;
          }
        } else if (word === "for") {
          highlighted += `<span class="lm-keyword">${word}</span>`;
          // Look ahead for loop variable
          let n = j;
          while (n < line.length && line[n] === " ") { n++; }
          if (n < line.length && /[a-zA-Z_]/.test(line[n])) {
            let p = n;
            while (p < line.length && /[a-zA-Z0-9_]/.test(line[p])) { p++; }
            const varName = line.slice(n, p);
            if (varName !== "in") {
              highlighted += escapeHtml(line.slice(j, n));
              highlighted += `<span class="lm-var-decl">${escapeHtml(varName)}</span>`;
              i = p;
              prevWord = word;
              continue;
            }
          }
        } else {
          highlighted += `<span class="lm-keyword">${word}</span>`;
        }
        i = j;
        prevWord = word;
        continue;
      }

      if (DECL_KEYWORDS.has(word)) {
        highlighted += `<span class="lm-decl">${word}</span>`;
        // Look ahead for type name (uppercase start)
        if (DECL_WITH_TYPE.has(word)) {
          let n = j;
          while (n < line.length && line[n] === " ") { n++; }
          if (n < line.length && /[A-Z]/.test(line[n])) {
            let p = n;
            while (p < line.length && /[a-zA-Z0-9_]/.test(line[p])) { p++; }
            highlighted += escapeHtml(line.slice(j, n));
            highlighted += `<span class="lm-type-def">${escapeHtml(line.slice(n, p))}</span>`;
            i = p;
            prevWord = word;
            continue;
          }
        }
        i = j;
        prevWord = word;
        continue;
      }

      if (AI_KEYWORDS.has(word)) {
        highlighted += `<span class="lm-ai">${word}</span>`;
        i = j;
        prevWord = word;
        continue;
      }

      if (LOGICAL_OPERATORS.has(word)) {
        highlighted += `<span class="lm-operator">${word}</span>`;
        i = j;
        prevWord = word;
        continue;
      }

      if (CONSTANTS.has(word)) {
        highlighted += `<span class="lm-constant">${word}</span>`;
        i = j;
        prevWord = word;
        continue;
      }

      if (BUILTIN_TYPES.has(word)) {
        highlighted += `<span class="lm-type">${word}</span>`;
        i = j;
        prevWord = word;
        continue;
      }

      // Uppercase word followed by ( => type constructor
      if (word[0] >= "A" && word[0] <= "Z" && followedByParen) {
        highlighted += `<span class="lm-constructor">${escapeHtml(word)}</span>`;
        i = j;
        prevWord = word;
        continue;
      }

      // Uppercase word => type annotation
      if (word[0] >= "A" && word[0] <= "Z") {
        highlighted += `<span class="lm-type-ann">${escapeHtml(word)}</span>`;
        i = j;
        prevWord = word;
        continue;
      }

      // Lowercase word followed by ( => function call
      if (followedByParen && !CONTROL_KEYWORDS.has(word) && !DECL_KEYWORDS.has(word)) {
        highlighted += `<span class="lm-func-call">${escapeHtml(word)}</span>`;
        i = j;
        prevWord = word;
        continue;
      }

      // Lowercase word followed by : => named parameter
      if (followedByColon && prevWord !== "match") {
        highlighted += `<span class="lm-param-label">${escapeHtml(word)}</span>`;
        i = j;
        prevWord = word;
        continue;
      }

      // Regular identifier
      highlighted += escapeHtml(word);
      i = j;
      prevWord = word;
      continue;
    }

    // Multi-char operators
    if (i + 1 < line.length) {
      const two = line.slice(i, i + 2);
      if (two === "=>" || two === "->" || two === "|>" || two === "==" || two === "!=" || two === "<=" || two === ">=" || two === "+=" || two === "-=" || two === "*=" || two === "/=" || two === "%=") {
        highlighted += `<span class="lm-operator">${escapeHtml(two)}</span>`;
        i += 2;
        continue;
      }
    }

    highlighted += escapeHtml(line[i]);
    i++;
  }

  return highlighted;
}

// ── Activate ──

export function activate(context: ExtensionContext) {
  context.subscriptions.push(
    commands.registerCommand("lumen.check", () => runLumenCommand(["check"])),
    commands.registerCommand("lumen.run", () => runLumenCommand(["run"])),
    commands.registerCommand("lumen.lint", () => runLumenCommand(["lint"])),
    commands.registerCommand("lumen.repl", openRepl),
    // Formatting and diagnostics come from the language server; format-on-save is
    // the standard `editor.formatOnSave` setting.
    commands.registerCommand("lumen.fmt", () => {
      const editor = window.activeTextEditor;
      if (!editor || !isLumenDocument(editor.document)) {
        window.showErrorMessage("Not a Lumen file");
        return;
      }
      return commands.executeCommand("editor.action.formatDocument");
    })
  );

  registerDebugger(context);

  const serverPath = resolveServerPath(context);

  const serverOptions: ServerOptions = {
    command: serverPath,
    args: [],
  };

  const outputChannel = window.createOutputChannel("Lumen Language Server", { log: true });
  outputChannel.appendLine("Lumen extension activating...");

  const clientOptions: LanguageClientOptions = {
    documentSelector: [
      { scheme: "file", language: "lumen" },
      { scheme: "file", language: "markdown", pattern: "**/*.lm.md" },
      { scheme: "file", pattern: "**/*.lumen" },
    ],
    synchronize: {
      fileEvents: [
        workspace.createFileSystemWatcher("**/*.lm"),
        workspace.createFileSystemWatcher("**/*.lm.md"),
        workspace.createFileSystemWatcher("**/*.lumen"),
      ],
    },
    outputChannel,
    revealOutputChannelOn: 3, // Error only
  };

  client = new LanguageClient(
    "lumenLsp",
    "Lumen Language Server",
    serverOptions,
    clientOptions
  );

  client.start();
  outputChannel.appendLine(`LSP client started (server: ${serverPath})`);

  // Markdown preview integration — highlight ```lumen fenced blocks
  return {
    extendMarkdownIt(md: any) {
      const defaultFence = md.renderer.rules.fence ||
        function (tokens: any, idx: any, options: any, _env: any, self: any) {
          return self.renderToken(tokens, idx, options);
        };

      md.renderer.rules.fence = (tokens: any, idx: any, options: any, env: any, self: any) => {
        const token = tokens[idx];
        const info = (token.info || "").trim().toLowerCase();

        if (info === "lumen") {
          const highlighted = highlightLumen(token.content);
          return `<pre class="lumen-preview"><code>${highlighted}</code></pre>`;
        }

        return defaultFence(tokens, idx, options, env, self);
      };

      return md;
    },
  };
}

export function deactivate(): Thenable<void> | undefined {
  if (!client) {
    return undefined;
  }
  return client.stop();
}
