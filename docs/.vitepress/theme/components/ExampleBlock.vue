<script setup lang="ts">
import { ref, useId } from 'vue';
import { openInPlayground } from '../playground-state';

const props = defineProps<{
  title: string;
  initialOpen?: boolean;
}>();

const isOpen = ref(props.initialOpen ?? false);
const container = ref<HTMLElement | null>(null);
const contentId = `example-content-${useId()}`;

function tryItOut() {
  const code = container.value?.querySelector('pre code')?.textContent;
  if (code) {
    openInPlayground({ source: code, title: props.title });
  }
}
</script>

<template>
  <div ref="container" class="example-block" :class="{ 'is-open': isOpen }">
    <div class="example-header">
      <button
        type="button"
        class="example-toggle"
        :aria-expanded="isOpen"
        :aria-controls="contentId"
        @click="isOpen = !isOpen"
      >
        <svg
          :class="{ 'is-rotated': isOpen }"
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
        <span class="example-title-text">{{ title }}</span>
      </button>
      <div class="example-actions">
        <button
          type="button"
          class="try-button"
          :aria-label="`Try it Out: ${title}`"
          @click="tryItOut"
        >
          <svg
            aria-hidden="true"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="2"
            width="12"
            height="12"
          >
            <polygon points="5 3 19 12 5 21 5 3" />
          </svg>
          Try it Out
        </button>
      </div>
    </div>
    <div :id="contentId" v-show="isOpen" class="example-content">
      <slot />
    </div>
  </div>
</template>

<style scoped>
.example-block {
  border: 1px solid var(--vp-c-divider);
  border-radius: 12px;
  margin: 1.5rem auto;
  max-width: 1400px;
  overflow: hidden;
  background: var(--vp-c-bg-soft);
  transition: border-color 0.3s cubic-bezier(0.4, 0, 0.2, 1),
    box-shadow 0.3s cubic-bezier(0.4, 0, 0.2, 1);
}

.example-block.is-open {
  border-color: var(--lumen-try-btn-border);
  box-shadow: 0 10px 30px -10px rgba(194, 24, 106, 0.14);
}

.example-header {
  padding: 6px 12px 6px 8px;
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 12px;
}

.example-toggle {
  flex: 1;
  min-width: 0;
  padding: 8px 10px;
  border: none;
  border-radius: 8px;
  background: transparent;
  font-size: 14px;
  font-weight: 600;
  text-align: left;
  display: flex;
  align-items: center;
  gap: 10px;
  color: var(--vp-c-text-1);
  cursor: pointer;
  user-select: none;
  transition: background-color 0.15s ease;
}

.example-toggle:hover {
  background: var(--vp-c-brand-soft);
}

.example-toggle:focus-visible,
.try-button:focus-visible {
  outline: 2px solid var(--lumen-focus-ring);
  outline-offset: 2px;
}

.example-title-text {
  min-width: 0;
  overflow-wrap: anywhere;
}

.example-toggle svg {
  flex-shrink: 0;
  transition: transform 0.2s ease;
  color: var(--lumen-muted-text);
}

.example-toggle svg.is-rotated {
  transform: rotate(90deg);
  color: var(--vp-c-brand-1);
}

.example-actions {
  flex-shrink: 0;
}

.try-button {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 6px 10px;
  min-height: 30px;
  background: var(--lumen-try-btn-bg);
  color: var(--lumen-try-btn-text);
  border: 1px solid var(--lumen-try-btn-border);
  border-radius: 6px;
  font-size: 11px;
  font-weight: 700;
  text-transform: uppercase;
  letter-spacing: 0.02em;
  cursor: pointer;
  transition: background-color 0.2s ease, color 0.2s ease, border-color 0.2s ease,
    transform 0.2s ease;
}

.try-button:hover {
  background: var(--play-button-bg);
  border-color: var(--play-button-bg);
  color: var(--play-button-text);
  transform: translateY(-1px);
}

.example-content {
  padding: 0 16px 16px;
  border-top: 1px solid var(--vp-c-divider);
}

.example-content :deep(div[class*='language-']) {
  margin: 8px 0 0;
}
</style>
