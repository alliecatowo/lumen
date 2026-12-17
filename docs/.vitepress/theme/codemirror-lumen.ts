import {
  HighlightStyle,
  StreamLanguage,
  StringStream,
  syntaxHighlighting,
} from "@codemirror/language";
import type { Extension } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { tags } from "@lezer/highlight";

const keywords = new Set([
  "cell", "end", "if", "else", "match", "for", "while", "return",
  "let", "mut", "enum", "record", "process", "effect", "handler", "grant",
  "use", "tool", "import", "async", "await", "try", "catch", "emit",
  "break", "continue", "fn", "in", "and", "or", "not", "is", "as",
  "when", "then", "bind", "with", "from", "where",
]);

const constants = new Set(["true", "false", "null"]);

const typeNames = new Set([
  "Int", "Float", "String", "Bool", "Null", "Json", "Bytes",
  "list", "map", "set", "tuple", "result", "Any",
]);

const builtins = new Set([
  "len", "length", "push", "pop", "append", "join", "split", "trim",
  "contains", "keys", "values", "to_string", "to_int", "to_float",
  "print", "range", "sort", "filter", "reduce", "ok", "err",
  "parallel", "race", "vote", "select", "timeout",
]);

interface LumenState {
  inString: boolean;
  inInterpolation: number;
}

const lumenStreamParser = {
  name: "lumen",
  startState(): LumenState {
    return { inString: false, inInterpolation: 0 };
  },
  token(stream: StringStream, state: LumenState): string | null {
    // Inside string interpolation
    if (state.inInterpolation > 0 && !state.inString) {
      if (stream.peek() === "}") {
        state.inInterpolation--;
        stream.next();
        return "string";
      }
      // Tokenize interpolation contents normally
      return tokenNormal(stream, state);
    }

    // Inside a string
    if (state.inString) {
      while (!stream.eol()) {
        const ch = stream.next();
        if (ch === "\\") {
          stream.next(); // skip escaped char
        } else if (ch === "{") {
          state.inInterpolation++;
          state.inString = false;
          return "string";
        } else if (ch === '"') {
          state.inString = false;
          return "string";
        }
      }
      return "string";
    }

    return tokenNormal(stream, state);
  },
  indent(): null {
    return null;
  },
};

function tokenNormal(stream: StringStream, state: LumenState): string | null {
  // Whitespace
  if (stream.eatSpace()) return null;

  // Comment
  if (stream.match("#")) {
    stream.skipToEnd();
    return "lineComment";
  }

  // String
  if (stream.peek() === '"') {
    stream.next();
    state.inString = true;
    // Read until end of string or interpolation
    while (!stream.eol()) {
      const ch = stream.next();
      if (ch === "\\") {
        stream.next();
      } else if (ch === "{") {
        state.inInterpolation++;
        state.inString = false;
        return "string";
      } else if (ch === '"') {
        state.inString = false;
        return "string";
      }
    }
    return "string";
  }

  // Numbers
  if (stream.match(/^0x[0-9a-fA-F]+/) ||
      stream.match(/^0b[01]+/) ||
      stream.match(/^0o[0-7]+/) ||
      stream.match(/^\d+\.\d+([eE][+-]?\d+)?/) ||
      stream.match(/^\d+([eE][+-]?\d+)?/)) {
    return "number";
  }

  // Multi-char operators (check before single char)
  if (stream.match("->") || stream.match("|>") ||
      stream.match("=>") || stream.match("..=") || stream.match("..") ||
      stream.match("?.") || stream.match("??") ||
      stream.match("==") || stream.match("!=") ||
      stream.match("<=") || stream.match(">=") ||
      stream.match("<<") || stream.match(">>") ||
      stream.match("**")) {
    return "operator";
  }

  // Single-char operators and punctuation
  const ch = stream.peek();
  if (ch && "+-*/%=<>!&|^~".includes(ch)) {
    stream.next();
    return "operator";
  }

  if (ch && "()[]{},:;.@".includes(ch)) {
    stream.next();
    return "punctuation";
  }

  // Identifiers and keywords
  if (stream.match(/^[a-zA-Z_][a-zA-Z0-9_]*/)) {
    const word = stream.current();
    if (keywords.has(word)) return "keyword";
    if (constants.has(word)) return "atom";
    if (typeNames.has(word)) return "typeName";
    if (builtins.has(word)) return "variableName.standard";
    // Uppercase start = type name
    if (word[0] >= "A" && word[0] <= "Z") return "typeName";
    return "variableName";
  }

  // Skip unknown
  stream.next();
  return null;
}

export const lumenLanguage = StreamLanguage.define(lumenStreamParser);

// WCAG AA light-mode syntax palette (all tokens >= 5.79:1 against #ffffff & active line)
export const lumenLightHighlightStyle = HighlightStyle.define([
  { tag: tags.keyword, color: "#0550ae", fontWeight: "600" },
  { tag: tags.atom, color: "#9a3412" },
  { tag: tags.number, color: "#9a3412" },
  { tag: tags.string, color: "#116329" },
  { tag: tags.lineComment, color: "#57606a", fontStyle: "italic" },
  { tag: tags.typeName, color: "#6639ba" },
  { tag: tags.variableName, color: "#1f2328" },
  { tag: tags.standard(tags.variableName), color: "#035388" },
  { tag: tags.operator, color: "#9e1c60" },
  { tag: tags.punctuation, color: "#3d444d" },
]);

// WCAG AA dark-mode syntax palette (all tokens >= 7.00:1 against #0d0d0d & active line)
export const lumenDarkHighlightStyle = HighlightStyle.define([
  { tag: tags.keyword, color: "#ff79bc", fontWeight: "600" },
  { tag: tags.atom, color: "#f0b27a" },
  { tag: tags.number, color: "#f0b27a" },
  { tag: tags.string, color: "#8ce99a" },
  { tag: tags.lineComment, color: "#9ca3af", fontStyle: "italic" },
  { tag: tags.typeName, color: "#f4d06f" },
  { tag: tags.variableName, color: "#f0f4f8" },
  { tag: tags.standard(tags.variableName), color: "#7cc4fa" },
  { tag: tags.operator, color: "#df9cf5" },
  { tag: tags.punctuation, color: "#cbd5e1" },
]);

export const lumenHighlightStyle = lumenDarkHighlightStyle;

export const lumenLightEditorTheme = EditorView.theme(
  {
    "&": {
      backgroundColor: "#ffffff",
      color: "#1f2328",
      fontSize: "13px",
      height: "100%",
    },
    ".cm-content": {
      fontFamily: "var(--vp-font-family-mono)",
      lineHeight: "1.6",
      padding: "12px 0",
      caretColor: "#b81466",
    },
    "&.cm-focused .cm-cursor": {
      borderLeftColor: "#b81466",
      borderLeftWidth: "2px",
    },
    "&.cm-focused .cm-selectionBackground, .cm-selectionBackground, .cm-content ::selection":
      {
        backgroundColor: "rgba(194, 24, 106, 0.18) !important",
      },
    ".cm-activeLine": {
      backgroundColor: "rgba(194, 24, 106, 0.06)",
    },
    ".cm-gutters": {
      backgroundColor: "#f6f8fa",
      color: "#57606a",
      border: "none",
      borderRight: "1px solid var(--vp-c-divider)",
    },
    ".cm-activeLineGutter": {
      backgroundColor: "rgba(194, 24, 106, 0.08)",
      color: "#a31257",
      fontWeight: "600",
    },
    ".cm-lineNumbers .cm-gutterElement": {
      padding: "0 8px 0 12px",
      minWidth: "32px",
      fontSize: "12px",
    },
    ".cm-matchingBracket": {
      backgroundColor: "rgba(194, 24, 106, 0.18)",
      outline: "1px solid rgba(194, 24, 106, 0.45)",
    },
    ".cm-searchMatch": {
      backgroundColor: "rgba(194, 24, 106, 0.16)",
      outline: "1px solid rgba(194, 24, 106, 0.4)",
    },
    ".cm-searchMatch.cm-searchMatch-selected": {
      backgroundColor: "rgba(194, 24, 106, 0.28)",
    },
    "&.cm-focused": {
      outline: "2px solid var(--lumen-focus-ring)",
      outlineOffset: "-2px",
    },
    ".cm-scroller": {
      overflow: "auto",
    },
  },
  { dark: false },
);

export const lumenDarkEditorTheme = EditorView.theme(
  {
    "&": {
      backgroundColor: "#0d0d0d",
      color: "#f0f4f8",
      fontSize: "13px",
      height: "100%",
    },
    ".cm-content": {
      fontFamily: "var(--vp-font-family-mono)",
      lineHeight: "1.6",
      padding: "12px 0",
      caretColor: "#ff79bc",
    },
    "&.cm-focused .cm-cursor": {
      borderLeftColor: "#ff79bc",
      borderLeftWidth: "2px",
    },
    "&.cm-focused .cm-selectionBackground, .cm-selectionBackground, .cm-content ::selection":
      {
        backgroundColor: "rgba(255, 121, 188, 0.24) !important",
      },
    ".cm-activeLine": {
      backgroundColor: "rgba(255, 121, 188, 0.08)",
    },
    ".cm-gutters": {
      backgroundColor: "#1a1a1a",
      color: "#9ca3af",
      border: "none",
      borderRight: "1px solid var(--vp-c-divider)",
    },
    ".cm-activeLineGutter": {
      backgroundColor: "rgba(255, 121, 188, 0.12)",
      color: "#ff79bc",
      fontWeight: "600",
    },
    ".cm-lineNumbers .cm-gutterElement": {
      padding: "0 8px 0 12px",
      minWidth: "32px",
      fontSize: "12px",
    },
    ".cm-matchingBracket": {
      backgroundColor: "rgba(255, 121, 188, 0.25)",
      outline: "1px solid rgba(255, 121, 188, 0.5)",
    },
    ".cm-searchMatch": {
      backgroundColor: "rgba(255, 121, 188, 0.22)",
      outline: "1px solid rgba(255, 121, 188, 0.45)",
    },
    ".cm-searchMatch.cm-searchMatch-selected": {
      backgroundColor: "rgba(255, 121, 188, 0.36)",
    },
    "&.cm-focused": {
      outline: "2px solid var(--lumen-focus-ring)",
      outlineOffset: "-2px",
    },
    ".cm-scroller": {
      overflow: "auto",
    },
  },
  { dark: true },
);

export function getLumenEditorThemeExtensions(dark: boolean): Extension[] {
  return [
    dark ? lumenDarkEditorTheme : lumenLightEditorTheme,
    syntaxHighlighting(dark ? lumenDarkHighlightStyle : lumenLightHighlightStyle),
  ];
}
