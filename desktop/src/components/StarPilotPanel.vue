<template>
  <span>
    <button class="mt-4 button" title="Register StarPilot to this calculator and install it" @click="openRegister">Register &amp; Install</button>
    <button class="mt-4 button gray-button" title="Buy StarPilot from the Starpath store" @click="buy">Buy</button>
    <button class="mt-4 button gray-button" :title="manualTitle" @click="openManual">Manual</button>
    <p v-if="installed && isTi89 && legacy" class="mt-4 p-3 rounded bg-green-100 text-green-900 text-sm">
      StarPilot-89 is installed. On the calculator's HOME screen, type spsetup() and press
      ENTER, then enter your original StarPilot-89 KEY on the calculator.
    </p>
    <p v-else-if="installed && isTi89" class="mt-4 p-3 rounded bg-green-100 text-green-900 text-sm">
      StarPilot-89 is registered to this calculator and installed. On the calculator's HOME
      screen, type spsetup() and press ENTER.
    </p>
    <p v-else-if="installed" class="mt-4 p-3 rounded bg-green-100 text-green-900 text-sm">
      StarPilot is registered to this calculator and is being sent to it. When the transfer
      finishes, open StarPilot on the calculator.
    </p>

    <div v-if="registerOpen" class="fixed inset-0 z-50 flex items-center justify-center overlay"
         role="dialog" aria-modal="true" aria-label="Register StarPilot">
      <form class="bg-white rounded-lg shadow-xl p-6 max-w-full mx-4" style="width: 30rem" @submit.prevent="register">
        <p class="font-bold">Register StarPilot</p>
        <p v-if="isTi89 && legacy" class="mt-2 text-sm text-gray-700">
          SP-Link downloads StarPilot-89 and installs it on this {{ calcName }}. No new code is
          needed: you enter your original StarPilot-89 KEY on the calculator, as before.
        </p>
        <p v-else class="mt-2 text-sm text-gray-700">
          Type the registration code from your StarPilot purchase email. SP-Link registers it to
          this {{ calcName }}, then downloads StarPilot and installs it. Each code registers a
          limited number of calculators.
        </p>
        <p v-if="isTi89" class="mt-2 text-sm text-gray-700">
          Quit StarPilot-89 on the calculator before you start: if it is running, press <b>ON</b>.
          Then leave the calculator on its HOME screen until SP-Link has finished installing.
        </p>
        <template v-if="!(isTi89 && legacy)">
          <input ref="code" v-model="code"
                 class="mt-4 shadow appearance-none border rounded w-full py-2 px-3 text-gray-700 leading-tight tabular-nums focus:outline-none focus:shadow-outline"
                 type="text" autocomplete="off" autocapitalize="characters" spellcheck="false"
                 placeholder="ABCD-EFGH-JKLM-NPQR" maxlength="23" :disabled="working">
          <p v-if="code && !valid" class="mt-1 text-xs text-gray-600">{{ hint }}</p>
        </template>
        <label v-if="isTi89"
               class="flex items-start mt-4 p-3 rounded border border-gray-300 bg-gray-100 text-base font-semibold cursor-pointer">
          <input v-model="legacy" type="checkbox" class="legacy-box mr-3 flex-shrink-0" :disabled="working" @change="onLegacy">
          <span>I have an original StarPilot-89 KEY (often on a label in the calculator's lid)</span>
        </label>
        <p v-if="working && !isTi89" class="mt-2 text-sm text-gray-700">Registering and downloading StarPilot…</p>
        <p v-if="message" class="mt-2 p-2 rounded bg-red-100 text-red-800 text-sm select-text">{{ message }}</p>
        <div class="flex justify-end mt-4">
          <button v-if="!(isTi89 && legacy)" type="button" class="button gray-button mr-2" :disabled="working"
                  title="Buy StarPilot from the Starpath store" @click="buy">Buy a code</button>
          <button type="button" class="button gray-button mr-2" :disabled="working" @click="registerOpen = false">Cancel</button>
          <button type="submit" class="button" :disabled="!ready || working">{{ isTi89 && legacy ? 'Install' : 'Register & Install' }}</button>
        </div>
      </form>
    </div>

    <div v-if="askReplace" class="fixed inset-0 z-50 flex items-center justify-center overlay"
         role="alertdialog" aria-modal="true" aria-label="Replace StarPilot?">
      <div class="bg-white rounded-lg shadow-xl p-6 max-w-full mx-4" style="width: 28rem">
        <p class="font-bold">Replace StarPilot?</p>
        <p class="mt-2 text-sm text-gray-700">
          StarPilot is already on this {{ calcName }}. Installing the new copy replaces it and
          erases the sights and settings saved in it.
        </p>
        <div class="flex justify-end mt-4">
          <button ref="keep" type="button" class="button gray-button mr-2" @click="answerReplace(false)">Cancel</button>
          <button type="button" class="button" @click="answerReplace(true)">Replace</button>
        </div>
      </div>
    </div>
  </span>
</template>

<script lang="ts">
import {Component, Prop, Vue} from 'vue-property-decorator';
import {open} from '@tauri-apps/api/shell';
import {invoke} from '@tauri-apps/api/tauri';

// StarPilot in the Starpath store (the SP-Link menu's Buy StarPilot… is the same page).
const BUY_URL = 'https://store.starpath.com/products/starpilot-multi-platform-navigation-app';
// StarPilot's manuals on the web (the Help menu has both): these names always point at the
// latest edition.
const NSPIRE_MANUAL_URL = 'https://www.starpilotllc.com/downloads/StarPilot-Nspire-Manual.pdf';
const TI89_MANUAL_URL = 'https://www.starpilotllc.com/downloads/StarPilot-89-Manual.pdf';
// A registration code's symbols (SPKeyGen's SPKG::Code): no I, O, 0 or 1.
const CODE_SYMBOL = /[ABCDEFGHJKLMNPQRSTUVWXYZ23456789]/;

@Component
export default class StarPilotPanel extends Vue {
  @Prop({type: String, required: true}) private dev!: string;
  registerOpen = false;
  code = '';
  message = '';
  working = false;
  installed = false;
  // TI-89: the user has an original StarPilot-89 code, typed into the calculator itself, so
  // there is no code to register here: just install StarPilot-89.
  legacy = false;
  // Nspire: the "Replace StarPilot?" question is showing; replyReplace answers it.
  askReplace = false;
  replyReplace: ((replace: boolean) => void) | null = null;

  get isTi89() {
    return !!this.$devices.devices[this.dev]?.isTi89;
  }

  get calcName() {
    const d = this.$devices.devices[this.dev];
    return d?.info?.name || d?.ti89Info?.name || 'calculator';
  }

  // The code as typed, without spaces and dashes, upper case.
  get symbols() {
    return this.code.replace(/[\s-]/g, '').toUpperCase();
  }

  get valid() {
    return this.symbols.length === 16 && [...this.symbols].every(c => CODE_SYMBOL.test(c));
  }

  // The dialog's button can go: a valid code, or nothing needed for a legacy TI-89 user.
  get ready() {
    return (this.isTi89 && this.legacy) || this.valid;
  }

  get hint() {
    const bad = [...this.symbols].find(c => !CODE_SYMBOL.test(c));
    if (bad) return `"${bad}" isn't used in codes. They have letters and digits, but no I, O, 0 or 1.`;
    return `${this.symbols.length} of 16 letters and digits`;
  }

  // Esc closes the dialog, wherever the focus is (not while it is working). While the replace
  // question shows, Esc answers it with Cancel.
  onKey(e: KeyboardEvent) {
    if (e.key !== 'Escape' && e.key !== 'Esc') return;
    if (this.askReplace) this.answerReplace(false);
    else if (this.registerOpen && !this.working) this.registerOpen = false;
  }

  // Ask whether to replace the StarPilot already on the calculator; Cancel is focused.
  confirmReplace(): Promise<boolean> {
    return new Promise(resolve => {
      this.replyReplace = resolve;
      this.askReplace = true;
      this.$nextTick(() => (this.$refs.keep as HTMLButtonElement | undefined)?.focus());
    });
  }

  answerReplace(replace: boolean) {
    const reply = this.replyReplace;
    this.askReplace = false;
    this.replyReplace = null;
    reply?.(replace);
  }

  mounted() {
    window.addEventListener('keydown', this.onKey);
  }

  beforeDestroy() {
    window.removeEventListener('keydown', this.onKey);
  }

  buy() {
    open(BUY_URL);
  }

  get manualTitle() {
    return this.isTi89 ? "StarPilot-89's manual, on the web" : "StarPilot for TI-Nspire's manual, on the web";
  }

  openManual() {
    open(this.isTi89 ? TI89_MANUAL_URL : NSPIRE_MANUAL_URL);
  }

  openRegister() {
    this.code = '';
    this.message = '';
    this.legacy = false;
    this.registerOpen = true;
    this.$nextTick(() => (this.$refs.code as HTMLInputElement | undefined)?.focus());
  }

  onLegacy() {
    this.message = '';
    if (!this.legacy) this.$nextTick(() => (this.$refs.code as HTMLInputElement | undefined)?.focus());
  }

  // Register the code to this calculator and download its StarPilot.tns (one request to the
  // StarPilot server), then send it to the calculator's top folder. A StarPilot already there
  // holds the owner's sights and settings, so it is replaced only if they say so; Cancel sends
  // nothing and leaves the calculator as it was.
  async register() {
    if (!this.ready || this.working) return;
    if (this.isTi89) return this.registerTi89();
    const id = this.$devices.devices[this.dev]?.info?.id;
    if (!id) {
      this.message = "SP-Link could not read this calculator's ID. Unplug it and plug it back in.";
      return;
    }
    this.message = '';
    this.working = true;
    try {
      const path = await invoke('register_starpilot', {code: this.symbols, id}) as string;
      const files = await this.$devices.listDir(this.dev, '');
      const old = files.find(f => !f.isDir && f.path.toLowerCase() === 'starpilot.tns');
      if (old) {
        if (!(await this.confirmReplace())) {
          this.registerOpen = false;
          this.working = false;
          return;
        }
        await this.$devices.delete(this.dev, [{...old, path: `/${old.path}`}]);
      }
      await this.$devices.uploadPaths?.(this.dev, '', [path]);
      this.registerOpen = false;
      this.installed = true;
    } catch (e) {
      console.error(e);
      this.message = typeof e === 'string' ? e : String(e);
    }
    this.working = false;
  }

  // A TI-89 Titanium: the backend fetches the licence (splic.89y, from calc.cgi) and
  // StarPilot-89, and sends them all; its progress shows in Ti89Files' progress dialog. A
  // legacy user gets StarPilot-89 only.
  async registerTi89() {
    const device = this.$devices.devices[this.dev];
    const [busNumber, address] = this.dev.split(':').map(Number);
    this.message = '';
    this.working = true;
    try {
      await invoke('ti89_register', {busNumber, address, code: this.symbols, legacy: this.legacy});
      this.registerOpen = false;
      this.installed = true;
    } catch (e) {
      console.error(e);
      this.message = typeof e === 'string' ? e : String(e);
    }
    if (device?.ti89Progress) this.$delete(device, 'ti89Progress');
    if (device) this.$set(device, 'listVersion', (device.listVersion || 0) + 1);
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

.legacy-box {
  width: 1.35rem;
  height: 1.35rem;
  margin-top: 0.1rem;
}
</style>
