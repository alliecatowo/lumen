import { ref } from "vue";

export type PlaygroundHandoff = {
  source: string;
  entry?: string | null;
  title?: string;
  originPath?: string;
  originTitle?: string;
};

const STORAGE_KEY = "lumen:playground:handoff";
const MAX_HASH_ENCODED_LEN = 4000;

export const playgroundHandoff = ref<PlaygroundHandoff | null>(null);
export const playgroundSource = ref<string | null>(null);

function encodeBase64UrlUtf8(text: string): string {
  const bytes = new TextEncoder().encode(text);
  let binary = "";
  for (let i = 0; i < bytes.length; i++) {
    binary += String.fromCharCode(bytes[i]);
  }
  return btoa(binary).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

function decodeBase64UrlUtf8(encoded: string): string | null {
  try {
    const padded = encoded.replace(/-/g, "+").replace(/_/g, "/");
    const mod = padded.length % 4;
    const b64 = mod === 0 ? padded : padded + "=".repeat(4 - mod);
    const binary = atob(b64);
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i++) {
      bytes[i] = binary.charCodeAt(i);
    }
    return new TextDecoder().decode(bytes);
  } catch {
    return null;
  }
}

export function openInPlayground(
  handoff: PlaygroundHandoff,
  router?: { go: (href: string) => void | Promise<void> },
  playgroundUrl = "/playground",
) {
  if (typeof document !== "undefined") {
    const el = document.querySelector(".wasm-playground");
    if (el) {
      playgroundHandoff.value = handoff;
      const reduceMotion = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
      el.scrollIntoView({ behavior: reduceMotion ? "auto" : "smooth" });
      return;
    }
  }

  if (typeof sessionStorage !== "undefined") {
    try {
      sessionStorage.setItem(STORAGE_KEY, JSON.stringify(handoff));
    } catch {
      // Ignore storage quota / private mode failures; URL hash fallback handles short snippets.
    }
  }

  let targetUrl = playgroundUrl;
  try {
    const encoded = encodeBase64UrlUtf8(handoff.source);
    if (encoded.length <= MAX_HASH_ENCODED_LEN) {
      const params = new URLSearchParams();
      params.set("code", encoded);
      if (handoff.entry) {
        params.set("entry", handoff.entry);
      }
      targetUrl = `${playgroundUrl}#${params.toString()}`;
    }
  } catch {
    // Fallback to plain playground URL with sessionStorage handoff.
  }

  if (router) {
    void router.go(targetUrl);
  } else if (typeof window !== "undefined") {
    window.location.assign(targetUrl);
  }
}

export function parsePlaygroundHash(hashString: string): PlaygroundHandoff | null {
  if (!hashString || !hashString.startsWith("#")) return null;
  const params = new URLSearchParams(hashString.slice(1));
  const encoded = params.get("code");
  if (!encoded) return null;
  const decoded = decodeBase64UrlUtf8(encoded);
  if (!decoded) return null;
  const entry = params.get("entry");
  return {
    source: decoded,
    entry: entry && entry.length > 0 ? entry : null,
  };
}

export function consumePlaygroundHandoff(): PlaygroundHandoff | null {
  if (playgroundHandoff.value) {
    const val = playgroundHandoff.value;
    playgroundHandoff.value = null;
    return val;
  }

  if (typeof sessionStorage !== "undefined") {
    try {
      const raw = sessionStorage.getItem(STORAGE_KEY);
      if (raw) {
        sessionStorage.removeItem(STORAGE_KEY);
        const parsed = JSON.parse(raw) as PlaygroundHandoff;
        if (parsed && typeof parsed.source === "string") {
          return parsed;
        }
      }
    } catch {
      // Ignore malformed storage entries.
    }
  }

  if (typeof window !== "undefined" && window.location.hash) {
    return parsePlaygroundHash(window.location.hash);
  }

  return null;
}

export function toRouteRelativePath(pathname: string, base = "/"): string {
  const normBase = base.endsWith("/") ? base : `${base}/`;
  if (normBase !== "/") {
    if (pathname === normBase.slice(0, -1)) return "/";
    if (pathname.startsWith(normBase)) {
      return `/${pathname.slice(normBase.length)}`;
    }
  }
  return pathname.startsWith("/") ? pathname : `/${pathname}`;
}

export function loadIntoPlayground(source: string, playgroundUrl = "/playground") {
  playgroundSource.value = source;
  openInPlayground({ source }, undefined, playgroundUrl);
}
