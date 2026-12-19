import { h } from "vue";
import DefaultTheme from "vitepress/theme";
import WasmPlayground from "./components/WasmPlayground.vue";
import CodeBlockRunner from "./components/CodeBlockRunner.vue";
import ExampleBlock from "./components/ExampleBlock.vue";
// Self-hosted fonts (no third-party requests from the site).
import "@fontsource/space-grotesk/400.css";
import "@fontsource/space-grotesk/500.css";
import "@fontsource/space-grotesk/700.css";
import "@fontsource/jetbrains-mono/400.css";
import "@fontsource/jetbrains-mono/600.css";
import "./custom.css";

export default {
  ...DefaultTheme,
  Layout: () =>
    h(DefaultTheme.Layout, null, {
      "layout-bottom": () => h(CodeBlockRunner),
    }),
  enhanceApp({ app }: { app: any }) {
    app.component("WasmPlayground", WasmPlayground);
    app.component("CodeBlockRunner", CodeBlockRunner);
    app.component("ExampleBlock", ExampleBlock);
  },
};
