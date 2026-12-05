<template>
  <div>
    <h1 class="text-3xl">Driver required</h1>
    <p class="mt-2">
      Windows needs a driver before SP-Link can talk to this calculator. Installing it takes
      about a minute. Windows asks for an administrator's permission first.
    </p>
    <button class="mt-4 button" :disabled="working" @click="install">Install driver</button>
    <p v-if="working" class="mt-2 text-sm text-gray-700">
      Installing the driver… If Windows asks whether to allow changes, answer Yes.
    </p>
    <p v-if="message" class="mt-2 p-2 rounded bg-red-100 text-red-800 text-sm select-text whitespace-pre-wrap">{{ message }}</p>
    <p class="mt-4 text-sm text-gray-600">
      The driver is Microsoft's, part of Windows. While the calculator uses it, TI's own
      software can't see it: SP-Link's "TI driver" button switches it back.
    </p>
    <p class="mt-2 text-sm">
      <a href="#" class="text-blue-600" @click.prevent="byHand">Install it by hand instead</a>
    </p>
  </div>
</template>

<script lang="ts">
import {Component, Prop, Vue} from 'vue-property-decorator';
import {open} from '@tauri-apps/api/shell';

@Component
export default class DriverInstall extends Vue {
  @Prop({type: String, required: true}) private dev!: string;
  working = false;
  message = '';

  async install() {
    if (this.working || !this.$devices.installDriver) return;
    this.message = '';
    this.working = true;
    try {
      if (!(await this.$devices.installDriver(this.dev))) {
        this.message = 'The driver is installed, but SP-Link does not see the calculator yet. ' +
          'Unplug it and plug it back in.';
      }
    } catch (e) {
      console.error(e);
      this.message = typeof e === 'string' ? e : String(e);
    }
    this.working = false;
  }

  byHand() {
    open('https://github.com/lsoltero/SP-Link/blob/starpilot/docs/windows-driver.md');
  }
}
</script>

<style scoped lang="scss">
.button {
  @apply bg-blue-500 text-white rounded px-6 py-2.5 font-bold;
  &:disabled {
    cursor: not-allowed;
    opacity: 0.5;
  }

  &:focus {
    outline: none;
  }
}
</style>
