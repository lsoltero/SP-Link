<template>
  <div v-if="question" class="fixed inset-0 z-50 flex items-center justify-center overlay"
       role="alertdialog" aria-modal="true" :aria-label="title">
    <div class="bg-white rounded-lg shadow-xl p-6 max-w-full mx-4" style="width: 28rem">
      <p class="font-bold">{{ title }}</p>
      <p class="mt-2 text-sm text-gray-700 break-words" :title="question.dir">
        {{ count === 1 ? '1 file' : `${count} files` }} in “{{ folder }}” already
        {{ count === 1 ? 'has this name' : 'have these names' }}:
      </p>
      <ul class="mt-2 text-sm text-gray-900">
        <li v-for="name in shown" :key="name" class="truncate" :title="name">{{ name }}</li>
        <li v-if="count > shown.length" class="text-gray-700">and {{ count - shown.length }} more</li>
      </ul>
      <p class="mt-2 text-sm text-gray-700">{{ skipText }}</p>
      <div class="flex justify-end mt-4">
        <button ref="skip" type="button" class="button gray-button mr-2" @click="answer(false)">Skip</button>
        <button type="button" class="button" @click="answer(true)">Replace</button>
      </div>
    </div>
  </div>
</template>

<script lang="ts">
import {Component, Vue, Watch} from 'vue-property-decorator';
import type devices from '@/components/devices';

// The names listed before "and N more".
const SHOWN = 5;

// Asks before a download replaces files on this computer ($devices.askReplace), for every
// calculator. Esc is Skip.
@Component
export default class ReplaceFiles extends Vue {
  get question() {
    return (this.$devices as typeof devices).replaceQuestion;
  }

  get count() {
    return this.question?.names.length || 0;
  }

  get title() {
    return this.count === 1 ? 'Replace this file?' : 'Replace these files?';
  }

  get folder() {
    const dir = this.question?.dir || '';
    return dir.split(/[\\/]/).filter(p => p).pop() || dir;
  }

  get shown() {
    const names = this.question?.names || [];
    // "and 1 more" would take the line the name itself does.
    return names.length <= SHOWN + 1 ? names : names.slice(0, SHOWN);
  }

  get skipText() {
    const keep = this.count === 1 ? 'Skip keeps it as it is' : 'Skip keeps them as they are';
    const others = this.question?.others || 0;
    if (!others) return `${keep} and downloads nothing.`;
    return `${keep} and downloads the other ${others === 1 ? 'file' : `${others} files`}.`;
  }

  answer(replace: boolean) {
    this.question?.reply(replace);
  }

  onKey(e: KeyboardEvent) {
    if (this.question && (e.key === 'Escape' || e.key === 'Esc')) this.answer(false);
  }

  @Watch('question')
  onQuestion() {
    if (this.question) this.$nextTick(() => (this.$refs.skip as HTMLButtonElement | undefined)?.focus());
  }

  mounted() {
    window.addEventListener('keydown', this.onKey);
  }

  beforeDestroy() {
    window.removeEventListener('keydown', this.onKey);
    // Never leave a download waiting for an answer.
    this.answer(false);
  }
}
</script>

<style scoped lang="scss">
.overlay {
  background: rgba(0, 0, 0, 0.4);
}

.button {
  @apply bg-blue-500 text-white rounded px-6 py-2.5 font-bold;
  &:focus {
    outline: none;
  }
}

.gray-button {
  @apply bg-gray-400 text-gray-800;
}
</style>
