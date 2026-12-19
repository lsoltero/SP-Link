<template>
  <div class="home h-full overflow-hidden">
    <div class="flex flex-row h-full">
      <div class="flex-shrink-0 border-r w-64">
        <device-select :selected.sync="selectedCalculator"/>
        <div class="overflow-auto h-full px-4 py-4">
          <driver-install v-if="needsDrivers && isWindows" :dev="selectedCalculator"/>
          <div v-else-if="needsDrivers && !isLinux">
            <h1 class="text-3xl">Drivers required</h1>
            <p>The WinUSB driver is required to use this device.</p>
            <p class="text-center mt-2">
              <a href="#" @click.prevent="installDrivers()" class="text-blue-600">See installation instructions</a>
            </p>
          </div>
          <div v-else-if="needsDrivers && isLinux">
            <h1 class="text-3xl">udev rules required</h1>
            <p>udev rules are required to access this device.</p>
            <p class="text-center mt-2">
              <a href="#" @click.prevent="installDrivers('linux')" class="text-blue-600">See installation
                instructions</a>
            </p>
          </div>
          <div v-else-if="calculator && openError">
            <h1 class="text-2xl">Can't open the calculator</h1>
            <p class="mt-2 p-2 rounded bg-red-100 text-red-800 text-sm select-text whitespace-pre-wrap">{{ openError }}</p>
            <!-- On the cable, the message itself says what to do (src-tauri/src/ti89/dbus.rs). -->
            <p v-if="!calculator.isCable" class="mt-2 text-sm text-gray-700">
              <template v-if="calculator.isTi89">If StarPilot-89 is running, press <b>ON</b> to quit it.</template>
              Check that it is on and showing its home screen. Then unplug it, plug it back in and
              try again.
              <template v-if="isWindows">
                Or restart its connection from here (Windows asks for an administrator's permission).
              </template>
            </p>
            <button class="mt-4 open-button" :disabled="opening || restarting" @click="openSelected">Try again</button>
            <button v-if="isWindows" class="mt-2 open-button gray" :disabled="opening || restarting"
                    @click="restartConnection">Restart the connection</button>
            <p v-if="restarting" class="mt-2 text-sm text-gray-700">
              Restarting… If Windows asks whether to allow changes, answer Yes.
            </p>
          </div>
          <div v-else-if="calculator && !calculator.info && !calculator.ti89Info" class="flex flex-col items-center justify-center h-full text-center">
            <div class="lds-dual-ring"/>
            <p class="mt-2 text-gray-700">Connecting to the calculator…</p>
            <p v-if="slowConnect" class="mt-1 text-sm text-gray-600">This can take up to 20 seconds.</p>
          </div>
          <div v-else-if="calculator && calculator.ti89Info" class="calc-panel">
            <ti89-panel :dev="selectedCalculator"/>
            <driver-restore v-if="isWindows" :dev="selectedCalculator"/>
          </div>
          <div v-else-if="calculator && calculator.info" class="calc-panel">
            <calc-info :info="calculator.info" :dev="selectedCalculator" :show-upload-os="false">
              <template #actions>
                <os-update :dev="selectedCalculator" :info="calculator.info"/>
                <star-pilot-panel :dev="selectedCalculator"/>
                <driver-restore v-if="isWindows" :dev="selectedCalculator"/>
              </template>
            </calc-info>
          </div>
        </div>
      </div>
      <div class="w-full">
        <div class="h-full">
          <ti89-files v-if="calculator && calculator.ti89Info" :key="selectedCalculator" :dev="selectedCalculator"/>
          <file-browser v-else-if="calculator && calculator.info" :dev="selectedCalculator"/>
        </div>
      </div>
    </div>
    <replace-files/>
  </div>
</template>

<script lang="ts">
import {Component, Vue, Watch} from 'vue-property-decorator';
import {open} from '@tauri-apps/api/shell';
import {invoke} from '@tauri-apps/api/tauri';
import CalcInfo from 'n-link-core/components/CalcInfo.vue';
import FileBrowser from 'n-link-core/components/FileBrowser.vue';
import DeviceSelect from "n-link-core/components/DeviceSelect.vue";
import StarPilotPanel from '@/components/StarPilotPanel.vue';
import OsUpdate from '@/components/OsUpdate.vue';
import DriverInstall from '@/components/DriverInstall.vue';
import DriverRestore from '@/components/DriverRestore.vue';
import Ti89Panel from '@/components/Ti89Panel.vue';
import Ti89Files from '@/components/Ti89Files.vue';
import ReplaceFiles from '@/components/ReplaceFiles.vue';

function sleep(ms: number) {
  return new Promise(resolve => setTimeout(resolve, ms));
}

@Component({
  components: {
    DeviceSelect,
    StarPilotPanel,
    OsUpdate,
    DriverInstall,
    DriverRestore,
    Ti89Panel,
    Ti89Files,
    ReplaceFiles,
    FileBrowser,
    CalcInfo,
  },
})
export default class Home extends Vue {
  selectedCalculator: string | null = null;
  // Why the selected calculator could not be opened, shown instead of its panel.
  openError: string | null = null;
  opening = false;
  restarting = false;
  // Set once an open has taken 5 s: on Windows a CX II's handshake can take up to ~18 s.
  slowConnect = false;

  @Watch('$devices.hasEnumerated')
  onEnumerated() {
    const first = Object.keys(this.$devices.devices)[0];
    if (first) this.selectedCalculator = first;
  }

  @Watch('$devices.devices')
  async onDeviceChange() {
    if (!this.selectedCalculator) {
      await sleep(1000);
      if (this.selectedCalculator) return;
      const first = Object.keys(this.$devices.devices)[0];
      if (first) this.selectedCalculator = first;
    } else if (!Object.keys(this.$devices.devices).includes(this.selectedCalculator)) {
      this.selectedCalculator = null;
      // go back and choose the first if available
      this.onDeviceChange();
    }
  }

  @Watch('selectedCalculator')
  async onSelectCalculator(dev: string | null) {
    this.openError = null;
    const d = dev ? this.$devices.devices[dev] : undefined;
    if (dev && d && !d.info && !d.ti89Info && !d.needsDrivers) {
      await this.openSelected();
    }
  }

  // Open the selected calculator. If that fails it stays selected, with the reason and Try
  // again, rather than being dropped without a word.
  async openSelected() {
    const dev = this.selectedCalculator;
    if (!dev || this.opening) return;
    this.openError = null;
    this.opening = true;
    this.slowConnect = false;
    const slow = setTimeout(() => (this.slowConnect = true), 5000);
    try {
      await this.$devices.open(dev);
    } catch (e) {
      console.error(e);
      if (this.selectedCalculator === dev && this.$devices.devices[dev]) {
        this.openError = typeof e === 'string' ? e : String(e);
      }
    }
    clearTimeout(slow);
    this.slowConnect = false;
    this.opening = false;
  }

  get calculator() {
    return this.selectedCalculator && this.$devices.devices[this.selectedCalculator];
  }

  get needsDrivers() {
    return this.selectedCalculator && this.$devices.devices[this.selectedCalculator]?.needsDrivers;
  }

  // Windows: restart the selected calculator's USB connection, as a replug would
  // (src-tauri/src/driver.rs). It then comes back as if plugged in, and opens.
  async restartConnection() {
    const dev = this.selectedCalculator;
    if (!dev || this.restarting) return;
    this.restarting = true;
    try {
      const [busNumber, address] = dev.split(':').map(Number);
      await invoke('restart_device', {busNumber, address});
    } catch (e) {
      console.error(e);
      if (this.selectedCalculator === dev) this.openError = typeof e === 'string' ? e : String(e);
    }
    this.restarting = false;
  }

  get isLinux() {
    return navigator.platform.includes('Linux');
  }

  get isWindows() {
    return navigator.platform.startsWith('Win');
  }

  installDrivers(platform = 'windows') {
    open(`https://lights0123.com/n-link/#${platform}`);
  }
}
</script>

<style lang="scss" scoped>
.open-button {
  @apply bg-blue-500 text-white rounded px-6 py-2.5 font-bold;
  &.gray {
    @apply bg-gray-400 text-gray-800;
  }
  &:disabled {
    cursor: not-allowed;
    opacity: 0.5;
  }

  &:focus {
    outline: none;
  }
}

// Stack the calculator's buttons (Refresh, Update OS, Register, Buy) full width.
.calc-panel ::v-deep .button {
  display: block;
  width: 100%;
}

.calc-panel ::v-deep .button > .flex {
  justify-content: center;
}

// ...but not the buttons inside their dialogs.
.calc-panel ::v-deep [role=dialog] .button {
  display: inline-block;
  width: auto;
}

.lds-dual-ring {
  display: inline-block;
  width: 80px;
  height: 80px;
}

.lds-dual-ring:after {
  $color: theme('colors.gray.400');
  content: " ";
  display: block;
  width: 64px;
  height: 64px;
  margin: 8px;
  border-radius: 50%;
  border: 6px solid $color;
  border-color: $color transparent $color transparent;
  animation: lds-dual-ring 1.2s linear infinite;
}
</style>
