<template>
  <div class="ti89-panel">
    <div v-if="error" class="mb-4 p-3 rounded bg-red-100 text-red-800 text-sm select-text">{{ error }}</div>
    <h2 class="text-center text-xl select-text">{{ info.name || 'TI-89 Titanium' }}</h2>
    <h3 class="text-center select-text">OS {{ info.osVersion }}</h3>
    <p v-if="info.cable" class="text-center text-sm text-gray-700">On the SilverLink cable</p>
    <p v-if="info.cable && !info.tested" class="mt-2 p-2 rounded bg-yellow-100 text-yellow-900 text-sm">
      SP-Link hasn't been tested with the {{ info.name }} yet. If anything goes wrong, please send
      SP-Link's log to helpdesk@starpath.com (Open the Log Folder, in SP-Link's menu).
    </p>
    <p v-if="info.cable && !info.amsOk" class="mt-2 p-2 rounded bg-yellow-100 text-yellow-900 text-sm">
      StarPilot-89 needs OS 2.00 or later, and this calculator has OS {{ info.osVersion }}.
      Update its OS with TI's software first:
      <a href="#" class="text-blue-600" @click.prevent="openTiUpdate">TI's instructions</a>.
    </p>
    <br>
    <template v-if="!info.cable">
    <div :title="`${formatSize(info.ramFree)} free`">
      <small class="block select-text">
        RAM: {{ formatSize(info.ramTotal - info.ramFree) }} / {{ formatSize(info.ramTotal) }} used
      </small>
      <div class="mb-2 bg-gray-300 rounded-full">
        <div :style="{width: `${used(info.ramFree, info.ramTotal)}%`}" class="bg-teal-400 py-1 rounded-full"/>
      </div>
    </div>
    <div :title="`${formatSize(info.flashFree)} free`">
      <small class="block select-text">
        Archive: {{ formatSize(info.flashTotal - info.flashFree) }} / {{ formatSize(info.flashTotal) }} used
      </small>
      <div class="mb-2 bg-gray-300 rounded-full">
        <div :style="{width: `${used(info.flashFree, info.flashTotal)}%`}" class="bg-blue-500 py-1 rounded-full"/>
      </div>
    </div>
    </template>
    <small class="block select-text">Boot: {{ info.bootVersion }}</small>
    <small class="block select-text">Hardware: {{ info.hwVersion }}</small>
    <p v-if="!info.batteryOk" class="mt-2 p-2 rounded bg-yellow-100 text-yellow-900 text-sm">
      The calculator's batteries are low.
    </p>
    <button class="mt-4 button" :disabled="refreshing" @click="refresh">Refresh</button>
    <ti89-os-update v-if="!info.cable" :dev="dev"/>
    <star-pilot-panel :dev="dev"/>
  </div>
</template>

<script lang="ts">
import {Component, Prop, Vue} from 'vue-property-decorator';
import {invoke} from '@tauri-apps/api/tauri';
import {open} from '@tauri-apps/api/shell';
import fileSize from 'filesize';
import type {Ti89Info} from '@/components/devices';
import StarPilotPanel from '@/components/StarPilotPanel.vue';
import Ti89OsUpdate from '@/components/Ti89OsUpdate.vue';

// The TI-89 Titanium's info (src-tauri/src/ti89), as CalcInfo is the TI-Nspire's, with
// Update OS (Ti89OsUpdate), Register and Buy (StarPilotPanel, which knows a TI-89).
@Component({components: {StarPilotPanel, Ti89OsUpdate}})
export default class Ti89Panel extends Vue {
  @Prop({type: String, required: true}) private dev!: string;
  refreshing = false;

  get info(): Ti89Info {
    return this.$devices.devices[this.dev]?.ti89Info as Ti89Info;
  }

  get error() {
    return this.$devices.devices[this.dev]?.error;
  }

  // TI's steps for updating a TI-89 or TI-92 Plus with AMS 2.0 or older (article 12047).
  openTiUpdate() {
    open('https://education.ti.com/en/customer-support/knowledge-base/other-graphing/troubleshooting-messages-unexpected-results/12047');
  }

  formatSize(n: number) {
    return fileSize(n || 0);
  }

  used(free: number, total: number) {
    return total ? 100 - (free / total) * 100 : 0;
  }

  // Memory changes with every transfer: read it again.
  async refresh() {
    if (this.refreshing) return;
    this.refreshing = true;
    try {
      const [busNumber, address] = this.dev.split(':').map(Number);
      const info = await invoke('ti89_info', {busNumber, address}) as Ti89Info;
      this.$set(this.$devices.devices[this.dev], 'ti89Info', info);
      // On the cable, Refresh greets the calculator again: it answered, so an earlier error is past.
      if (info.cable) {
        this.$set(this.$devices.devices[this.dev], 'name', `${info.name} (SilverLink)`);
        if (this.error) this.$delete(this.$devices.devices[this.dev], 'error');
      }
      this.$emit('refreshed');
    } catch (e) {
      console.error(e);
      this.$set(this.$devices.devices[this.dev], 'error', typeof e === 'string' ? e : String(e));
    }
    this.refreshing = false;
  }
}
</script>

<style scoped lang="scss">
.ti89-panel .button {
  @apply bg-blue-500 text-white rounded px-6 py-2.5 font-bold;
  display: block;
  width: 100%;
  &:disabled {
    cursor: not-allowed;
    opacity: 0.5;
  }

  &:focus {
    outline: none;
  }
}

.ti89-panel .gray-button {
  @apply bg-gray-400 text-gray-800;
}
</style>
