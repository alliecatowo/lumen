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
  "let", "enum", "record", "process", "effect", "handler", "grant",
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
  "len", "push", "pop", "append", "join", "split", "trim",
  "contains", "keys", "values", "to_string", "to_int", "to_float",
  "print", "range", "sort", "filter", "reduce", "ok", "err",
  "parallel", "race", "vote", "select", "timeout",
]);

interface LumenState {
  inString: boolean;
  // One entry per open "{...}" interpolation: the count of unclosed braces
  // inside it. StreamLanguage's default copyState clones this array.
  interpolations: number[];
}

// Consumes string text up to the closing quote, an interpolation, or line end.
function tokenString(stream: StringStream, state: LumenState): string {
  while (!stream.eol()) {
    const ch = stream.next();
    if (ch === "\\") {
      stream.next(); // skip escaped char
    } else if (ch === "{") {
      state.interpolations.push(0);
      state.inString = false;
      break;
    } else if (ch === '"') {
      state.inString = false;
      break;
    }
  }
  return "string";
}

const lumenStreamParser = {
  name: "lumen",
  startState(): LumenState {
    return { inString: false, interpolations: [] };
  },
  token(stream: StringStream, state: LumenState): string | null {
    if (state.inString) return tokenString(stream, state);

    // Inside string interpolation: braces may nest, and the brace that closes
    // the interpolation returns to the surrounding string.
    const open = state.interpolations.length - 1;
    if (open >= 0) {
      if (stream.peek() === "{") {
        state.interpolations[open]++;
      } else if (stream.peek() === "}") {
        if (state.interpolations[open] === 0) {
          stream.next();
          state.interpolations.pop();
          state.inString = true;
          return "string";
        }
        state.interpolations[open]--;
      }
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
    return tokenString(stream, state);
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

// Light and dark syntax highlight styles verified for WCAG 2.1 AA (>= 4.61:1)
export const lumenLightHighlightStyle = HighlightStyle.define([
  { tag: tags.keyword, color: "#0550ae", fontWeight: "600" },
  { tag: tags.atom, color: "#9a3412" },
  { tag: tags.number, color: "#9a3412" },
  { tag: tags.string, color: "#116329" },
  { tag: tags.lineComment, color: "#4b5563", fontStyle: "italic" },
  { tag: tags.typeName, color: "#6639ba" },
  { tag: tags.variableName, color: "#1f2328" },
  { tag: tags.standard(tags.variableName), color: "#035388" },
  { tag: tags.operator, color: "#9e1c60" },
  { tag: tags.punctuation, color: "#3d444d" },
]);

export const lumenDarkHighlightStyle = HighlightStyle.define([
  { tag: tags.keyword, color: "#ff8ec5", fontWeight: "600" },
  { tag: tags.atom, color: "#f0b27a" },
  { tag: tags.number, color: "#f0b27a" },
  { tag: tags.string, color: "#8ce99a" },
  { tag: tags.lineComment, color: "#aeb6c2", fontStyle: "italic" },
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
      caretColor: "#b81466",
      padding: "12px 0",
    },
    ".cm-cursor, .cm-dropCursor": {
      borderLeftColor: "#b81466",
      borderLeftWidth: "2px",
    },
    "&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground, .cm-content ::selection":
      {
        backgroundColor: "rgba(194, 24, 106, 0.18)",
      },
    ".cm-gutters": {
      backgroundColor: "#f6f8fa",
      color: "#57606a",
      borderRight: "1px solid var(--vp-c-divider)",
      fontSize: "12px",
    },
    ".cm-activeLineGutter": {
      backgroundColor: "rgba(194, 24, 106, 0.08)",
      color: "#a31257",
    },
    ".cm-activeLine": {
      backgroundColor: "rgba(194, 24, 106, 0.06)",
    },
    ".cm-matchingBracket": {
      backgroundColor: "rgba(194, 24, 106, 0.16)",
      outline: "1px solid rgba(163, 18, 87, 0.45)",
    },
    ".cm-searchMatch": {
      backgroundColor: "rgba(194, 24, 106, 0.16)",
      outline: "1px solid rgba(163, 18, 87, 0.45)",
    },
    ".cm-searchMatch.cm-searchMatch-selected": {
      backgroundColor: "rgba(194, 24, 106, 0.28)",
    },
    "&.cm-focused": {
      outline: "2px solid #0550ae",
      outlineOffset: "-2px",
    },
    ".cm-scroller": {
      fontFamily: "var(--vp-font-family-mono)",
      overflow: "auto",
      lineHeight: "1.6",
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
      caretColor: "#ff79bc",
      padding: "12px 0",
    },
    ".cm-cursor, .cm-dropCursor": {
      borderLeftColor: "#ff79bc",
      borderLeftWidth: "2px",
    },
    "&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground, .cm-content ::selection":
      {
        backgroundColor: "rgba(255, 121, 188, 0.24)",
      },
    ".cm-gutters": {
      backgroundColor: "#1a1a1a",
      color: "#9ca3af",
      borderRight: "1px solid var(--vp-c-divider)",
      fontSize: "12px",
    },
    ".cm-activeLineGutter": {
      backgroundColor: "rgba(255, 121, 188, 0.12)",
      color: "#ff79bc",
    },
    ".cm-activeLine": {
      backgroundColor: "rgba(255, 121, 188, 0.08)",
    },
    ".cm-matchingBracket": {
      backgroundColor: "rgba(255, 121, 188, 0.24)",
      outline: "1px solid rgba(255, 142, 197, 0.55)",
    },
    ".cm-searchMatch": {
      backgroundColor: "rgba(255, 121, 188, 0.22)",
      outline: "1px solid rgba(255, 142, 197, 0.55)",
    },
    ".cm-searchMatch.cm-searchMatch-selected": {
      backgroundColor: "rgba(255, 121, 188, 0.36)",
    },
    "&.cm-focused": {
      outline: "2px solid #ff8ec5",
      outlineOffset: "-2px",
    },
    ".cm-scroller": {
      fontFamily: "var(--vp-font-family-mono)",
      overflow: "auto",
      lineHeight: "1.6",
    },
  },
  { dark: true },
);

export function getLumenEditorThemeExtensions(dark: boolean): Extension[] {
  return [
    dark ? lumenDarkEditorTheme : lumenLightEditorTheme,
    syntaxHighlighting(
      dark ? lumenDarkHighlightStyle : lumenLightHighlightStyle,
    ),
  ];
}
