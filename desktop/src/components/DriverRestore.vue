<template>
  <span v-if="installed">
    <button class="mt-4 button gray-button" title="Use TI's driver for this calculator again"
            @click="confirmOpen = true">TI driver…</button>

    <div v-if="confirmOpen" class="fixed inset-0 z-50 flex items-center justify-center overlay"
         role="dialog" aria-modal="true" aria-label="Use TI's driver again">
      <div class="bg-white rounded-lg shadow-xl p-6 w-96 max-w-full mx-4">
        <p class="font-bold">Use TI's driver again?</p>
        <p class="mt-2 text-sm text-gray-700">
          SP-Link switches this calculator back to TI's driver, so that TI's own software can see
          it again. SP-Link then can't, until you click Install driver again. Windows asks for an
          administrator's permission.
        </p>
        <p v-if="working" class="mt-2 text-sm text-gray-700">
          Switching the driver… If Windows asks whether to allow changes, answer Yes.
        </p>
        <p v-if="message" class="mt-2 p-2 rounded bg-red-100 text-red-800 text-sm select-text">{{ message }}</p>
        <div class="flex justify-end mt-4">
          <button type="button" class="button gray-button mr-2" :disabled="working" @click="confirmOpen = false">Cancel</button>
          <button type="button" class="button" :disabled="working" @click="restore">Use TI's driver</button>
        </div>
      </div>
    </div>
  </span>
</template>

<script lang="ts">
import {Component, Prop, Vue} from 'vue-property-decorator';
import {invoke} from '@tauri-apps/api/tauri';

// Shown on Windows for a calculator SP-Link can use when TI's driver for it is on the PC too
// (src-tauri/src/driver.rs): switching back lets TI's own software see it.
@Component
export default class DriverRestore extends Vue {
  @Prop({type: String, required: true}) private dev!: string;
  installed = false;
  confirmOpen = false;
  working = false;
  message = '';

  async mounted() {
    try {
      const [busNumber, address] = this.dev.split(':').map(Number);
      this.installed = await invoke('driver_installed', {busNumber, address}) as boolean;
    } catch (e) {
      console.error(e);
    }
  }

  async restore() {
    if (this.working || !this.$devices.restoreTiDriver) return;
    this.message = '';
    this.working = true;
    try {
      await this.$devices.restoreTiDriver(this.dev);
      this.confirmOpen = false;
    } catch (e) {
      console.error(e);
      this.message = typeof e === 'string' ? e : String(e);
    }
    this.working = false;
  }
}
</script>

<style scoped lang="scss">
.overlay {
  background: rgba(0, 0, 0, 0.4);
}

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

.gray-button {
  @apply bg-gray-400 text-gray-800;
}
</style>
