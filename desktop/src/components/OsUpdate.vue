<template>
  <span>
    <p v-if="restarting" class="mt-4 p-3 rounded bg-blue-100 text-blue-900 text-sm">
      The OS has been sent. <b>On the calculator, press OK</b> to install it. The calculator
      then installs it and restarts. Keep it plugged in: SP-Link reconnects when it is back.
    </p>
    <button v-if="older && !busy && !restarting" class="mt-4 button" @click="ask">Update OS</button>
    <button v-if="showUpload" class="mt-4 button gray-button" @click="uploadFromFile">Upload OS</button>

    <div v-if="state === 'prompt'" class="fixed inset-0 z-50 flex items-center justify-center overlay"
         role="dialog" aria-modal="true" aria-label="Update the calculator's OS">
      <div class="bg-white rounded-lg shadow-xl p-6 w-96 max-w-full mx-4">
        <p class="font-bold">Update the calculator's OS?</p>
        <p class="mt-2 text-sm">
          This {{ target.model }} has OS {{ current }}. The latest is OS {{ targetVersion }}.
        </p>
        <ul class="mt-2 text-sm text-gray-700 list-disc pl-5">
          <li>
            SP-Link downloads it from Texas Instruments. Downloading it means you accept
            <a href="#" class="text-blue-600" @click.prevent="openPage">TI's licence</a>.
          </li>
          <li>It takes a few minutes. Keep the calculator plugged in until it restarts.</li>
          <li>Once updated, the calculator can't go back to an older OS.</li>
        </ul>
        <div class="flex justify-end mt-4">
          <button class="button gray-button mr-2" @click="state = 'idle'">Later</button>
          <button class="button" @click="download">Update</button>
        </div>
      </div>
    </div>

    <progress-dialog v-if="state === 'downloading'" :title="`Downloading OS ${targetVersion} from TI`"
                     :percent="percent" :detail="detail"/>

    <div v-if="state === 'failed'" class="fixed inset-0 z-50 flex items-center justify-center overlay"
         role="dialog" aria-modal="true" aria-label="The OS download failed">
      <div class="bg-white rounded-lg shadow-xl p-6 w-96 max-w-full mx-4">
        <p class="font-bold">Couldn't download the OS</p>
        <p class="mt-2 p-2 rounded bg-red-100 text-red-800 text-sm select-text">{{ error }}</p>
        <p class="mt-2 text-sm text-gray-700">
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

    <div v-if="state === 'sent'" class="fixed inset-0 z-50 flex items-center justify-center overlay"
         role="dialog" aria-modal="true" aria-label="Press OK on the calculator">
      <div class="bg-white rounded-lg shadow-xl p-6 w-96 max-w-full mx-4">
        <p class="font-bold">Press OK on the calculator</p>
        <p class="mt-2 text-base">
          The OS has been sent. The calculator now asks whether to install it:
          <b>press OK on the calculator</b> (or enter) to go ahead.
        </p>
        <p class="mt-2 text-sm text-gray-700">
          The calculator then installs the OS and restarts, which takes a few minutes. Keep it
          plugged in: SP-Link reconnects when it is back.
        </p>
        <div class="flex justify-end mt-4">
          <button class="button" @click="state = 'idle'">OK</button>
        </div>
      </div>
    </div>
  </span>
</template>

<script lang="ts">
import {Component, Prop, Vue, Watch} from 'vue-property-decorator';
import {invoke} from '@tauri-apps/api/tauri';
import {listen} from '@tauri-apps/api/event';
import {open} from '@tauri-apps/api/shell';
import fileSize from 'filesize';
import ProgressDialog from 'n-link-core/components/ProgressDialog.vue';
import type {Info, Version} from 'n-link-core/components/devices';

type OsTarget = Version & { model: string; file: string; page: string; force: boolean };

// Calculators already asked about, by device and OS, so a refresh doesn't ask again.
const asked = new Set<string>();

function versionString(v: Version) {
  return `${v.major}.${v.minor}.${v.patch}.${v.build}`;
}

function isOlder(v: Version, than: Version) {
  const a = [v.major, v.minor, v.patch, v.build];
  const b = [than.major, than.minor, than.patch, than.build];
  for (let i = 0; i < 4; i++) {
    if (a[i] !== b[i]) return a[i] < b[i];
  }
  return false;
}

// When the calculator's OS is older than the one SP-Link installs for its model, offer to
// download it from TI and install it. Upload OS (a file on the computer) appears only when the
// download fails, or when SP-Link has no OS for this model.
@Component({components: {ProgressDialog}})
export default class OsUpdate extends Vue {
  @Prop({type: String, required: true}) private dev!: string;
  @Prop({type: Object, required: true}) private info!: Info;
  target: OsTarget | null = null;
  targetLoaded = false;
  state: 'idle' | 'prompt' | 'downloading' | 'failed' | 'sent' = 'idle';
  failed = false;
  error = '';
  progress: { done: number; total: number } | null = null;
  stopListening?: () => void;

  get current() {
    return versionString(this.info.version);
  }

  get targetVersion() {
    return this.target ? versionString(this.target) : '';
  }

  get older() {
    return !!this.target && (this.target.force || isOlder(this.info.version, this.target));
  }

  get busy() {
    return this.state === 'downloading' || !!this.$devices.devices[this.dev]?.queue?.some(c => c.action === 'uploadOs');
  }

  get restarting() {
    return !!this.$devices.devices[this.dev]?.restarting;
  }

  get showUpload() {
    return this.targetLoaded && (!this.target || (this.older && this.failed));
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

  // The OS is on the calculator, which asks on its screen whether to install it (the CX and
  // CX II both do): tell the user to answer it there.
  @Watch('restarting')
  onRestarting(now: boolean) {
    if (now) this.state = 'sent';
  }

  @Watch('info', {immediate: true})
  async onInfo() {
    const ext = this.info.os_extension;
    try {
      this.target = await invoke('os_target', {osExtension: ext}) as OsTarget | null;
    } catch (e) {
      console.error(e);
      this.target = null;
    }
    this.targetLoaded = true;
    if (!this.older || this.busy) return;
    const key = `${this.dev} ${ext} ${this.current}`;
    if (asked.has(key)) return;
    asked.add(key);
    this.state = 'prompt';
  }

  async mounted() {
    const stop = await listen('osDownload', e => {
      this.progress = e.payload as { done: number; total: number };
    });
    if (this.isDestroyed) stop();
    else this.stopListening = stop;
  }

  isDestroyed = false;

  beforeDestroy() {
    this.isDestroyed = true;
    this.stopListening?.();
  }

  ask() {
    this.state = 'prompt';
  }

  openPage() {
    if (this.target) open(this.target.page);
  }

  async download() {
    if (!this.target) return;
    this.progress = null;
    this.state = 'downloading';
    try {
      const path = await invoke('download_os', {osExtension: this.info.os_extension}) as string;
      this.failed = false;
      this.state = 'idle';
      await this.$devices.uploadOsPath?.(this.dev, path);
    } catch (e) {
      console.error(e);
      this.failed = true;
      this.error = typeof e === 'string' ? e : String(e);
      this.state = 'failed';
    }
  }

  uploadFromFile() {
    this.state = 'idle';
    this.$devices.uploadOs(this.dev, this.info.os_extension.split('.').pop() as string);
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
