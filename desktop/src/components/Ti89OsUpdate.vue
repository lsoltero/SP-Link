<template>
  <span>
    <p v-if="installed" class="mt-4 p-3 rounded bg-blue-100 text-blue-900 text-sm">
      The calculator is installing its new OS and will restart, in a minute or two. Keep it
      plugged in: SP-Link reconnects when it is back.
    </p>

    <div v-if="state === 'prompt'" class="fixed inset-0 z-50 flex items-center justify-center overlay"
         role="dialog" aria-modal="true" aria-label="Update the calculator's OS">
      <div class="bg-white rounded-lg shadow-xl p-6 w-96 max-w-full mx-4">
        <p class="font-bold">Update the calculator's OS?</p>
        <p class="mt-2 text-sm">
          This TI-89 Titanium has OS {{ info.osVersion }}. The latest is OS {{ target.version }}.
        </p>
        <ul class="mt-2 text-sm text-gray-700 list-disc pl-5">
          <li>
            SP-Link downloads it from Texas Instruments. Downloading it means you accept
            <a href="#" class="text-blue-600" @click.prevent="openPage">TI's license</a>.
          </li>
          <li>
            Quit StarPilot-89 first if it is running (press <b>ON</b>), then leave the calculator
            on its HOME screen. The transfer takes about two minutes, then the calculator installs
            the OS on its own and restarts. Keep it plugged in.
          </li>
          <li>
            Variables in RAM are erased. Archived ones are kept: StarPilot-89 and its license are
            archived.
          </li>
        </ul>
        <div class="flex justify-end mt-4">
          <button class="button gray-button mr-2" @click="state = 'idle'">Later</button>
          <button class="button" @click="download">Update</button>
        </div>
      </div>
    </div>

    <div v-if="state === 'confirm'" class="fixed inset-0 z-50 flex items-center justify-center overlay"
         role="dialog" aria-modal="true" aria-label="Install this OS">
      <div class="bg-white rounded-lg shadow-xl p-6 w-96 max-w-full mx-4">
        <p class="font-bold">Install OS {{ fileVersion }} from this file?</p>
        <p class="mt-2 text-sm break-all select-text">{{ pendingPath }}</p>
        <ul class="mt-2 text-sm text-gray-700 list-disc pl-5">
          <li>
            Quit StarPilot-89 first if it is running (press <b>ON</b>), then leave the calculator
            on its HOME screen. The transfer takes about two minutes, then the calculator installs
            the OS on its own and restarts. Keep it plugged in.
          </li>
          <li>
            Variables in RAM are erased. Archived ones are kept: StarPilot-89 and its license are
            archived.
          </li>
        </ul>
        <div class="flex justify-end mt-4">
          <button class="button gray-button mr-2" @click="state = 'idle'">Cancel</button>
          <button class="button" @click="install(pendingPath)">Install</button>
        </div>
      </div>
    </div>

    <progress-dialog v-if="state === 'downloading'" :title="`Downloading OS ${target.version} from TI`"
                     :percent="percent" :detail="detail"/>

    <div v-if="state === 'failed'" class="fixed inset-0 z-50 flex items-center justify-center overlay"
         role="dialog" aria-modal="true" aria-label="The OS update failed">
      <div class="bg-white rounded-lg shadow-xl p-6 w-96 max-w-full mx-4">
        <p class="font-bold">{{ failedTitle }}</p>
        <p class="mt-2 p-2 rounded bg-red-100 text-red-800 text-sm select-text">{{ error }}</p>
        <p v-if="failedDownload" class="mt-2 text-sm text-gray-700">
          Check the internet connection and try again. Or install it from a file: on any computer,
          download {{ target.file }} from
          <a href="#" class="text-blue-600" @click.prevent="openPage">TI's page</a>,
          then press Upload OS.
        </p>
        <div class="flex justify-end mt-4">
          <button class="button gray-button mr-2" @click="state = 'idle'">Close</button>
          <button class="button gray-button mr-2" @click="uploadFromFile">Upload OS</button>
          <button class="button" @click="download">Try again</button>
        </div>
      </div>
    </div>
  </span>
</template>

<script lang="ts">
import {Component, Prop, Vue} from 'vue-property-decorator';
import {invoke} from '@tauri-apps/api/tauri';
import {listen} from '@tauri-apps/api/event';
import {open} from '@tauri-apps/api/shell';
import {open as openDialog} from '@tauri-apps/api/dialog';
import fileSize from 'filesize';
import ProgressDialog from 'n-link-core/components/ProgressDialog.vue';
import type {Ti89Info} from '@/components/devices';

type OsTarget = { version: string; file: string; page: string; force: boolean };

// Calculators already asked, by device and OS version: the prompt comes once.
const asked = new Set<string>();

// "3.10" < "3.10"? As numbers, major then minor.
function isOlder(have: string, want: string) {
  const [a, b] = [have, want].map(v => v.split('.').map(n => parseInt(n, 10) || 0));
  return a[0] < b[0] || (a[0] === b[0] && (a[1] || 0) < (b[1] || 0));
}

// The TI-89 Titanium's OS update, as OsUpdate is the Nspire's: when the calculator's OS is
// older than TI's (AMS 3.10), it asks once, then downloads it from TI (src-tauri/src/ti89
// ti89_download_os) and sends it with a progress bar (Ti89Files shows it). No buttons: if
// the download fails, the failure dialog offers Upload OS, from a .89u file the user has.
@Component({components: {ProgressDialog}})
export default class Ti89OsUpdate extends Vue {
  @Prop({type: String, required: true}) private dev!: string;
  target: OsTarget = {version: '', file: '', page: '', force: false};
  state: 'idle' | 'prompt' | 'confirm' | 'downloading' | 'installing' | 'failed' = 'idle';
  pendingPath = '';
  fileVersion = '';
  failedDownload = false;
  error = '';
  installed = false;
  progress: { done: number; total: number } | null = null;
  stopListening?: () => void;
  isDestroyed = false;

  get info(): Ti89Info {
    return this.$devices.devices[this.dev]?.ti89Info as Ti89Info;
  }

  get older() {
    return !!this.target.version && !!this.info &&
        (this.target.force || isOlder(this.info.osVersion, this.target.version));
  }

  get failedTitle() {
    return this.failedDownload ? "Couldn't download the OS" : "Couldn't install the OS";
  }

  get percent() {
    const p = this.progress;
    return p && p.total ? (p.done / p.total) * 100 : null;
  }

  get detail() {
    const p = this.progress;
    if (!p) return 'Connecting…';
    return p.total ? `${fileSize(p.done, {round: 1})} of ${fileSize(p.total, {round: 1})}` : fileSize(p.done, {round: 1});
  }

  async mounted() {
    const stop = await listen('osDownload', e => {
      this.progress = e.payload as { done: number; total: number };
    });
    if (this.isDestroyed) stop();
    else this.stopListening = stop;
    this.target = await invoke('ti89_os_target') as OsTarget;
    if (!this.older) return;
    const key = `${this.dev} ${this.info.osVersion}`;
    if (asked.has(key)) return;
    asked.add(key);
    this.state = 'prompt';
  }

  beforeDestroy() {
    this.isDestroyed = true;
    this.stopListening?.();
  }

  openPage() {
    open(this.target.page);
  }

  async download() {
    this.progress = null;
    this.state = 'downloading';
    let path: string;
    try {
      path = await invoke('ti89_download_os') as string;
    } catch (e) {
      console.error(e);
      this.failedDownload = true;
      this.error = typeof e === 'string' ? e : String(e);
      this.state = 'failed';
      return;
    }
    this.failedDownload = false;
    await this.install(path);
  }

  async uploadFromFile() {
    this.state = 'idle';
    const path = await openDialog({filters: [{name: 'TI-89 Titanium OS', extensions: ['89u']}]}) as string | null;
    if (!path) return;
    try {
      this.fileVersion = await invoke('ti89_os_file_version', {path}) as string;
    } catch (e) {
      this.failedDownload = false;
      this.error = typeof e === 'string' ? e : String(e);
      this.state = 'failed';
      return;
    }
    this.pendingPath = path;
    this.state = 'confirm';
  }

  async install(path: string) {
    const [busNumber, address] = this.dev.split(':').map(Number);
    const device = this.$devices.devices[this.dev];
    this.state = 'installing';
    try {
      await invoke('ti89_send_os', {busNumber, address, path});
      this.installed = true;
      this.state = 'idle';
    } catch (e) {
      console.error(e);
      this.error = typeof e === 'string' ? e : String(e);
      this.state = 'failed';
    }
    if (device?.ti89Progress) this.$delete(device, 'ti89Progress');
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
