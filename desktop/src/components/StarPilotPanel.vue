<template>
  <span>
    <button class="mt-4 button" title="Register StarPilot to this calculator and install it" @click="openRegister">Register</button>
    <button class="mt-4 button gray-button" title="Buy StarPilot from the Starpath store" @click="buy">Buy</button>

    <div v-if="registerOpen" class="fixed inset-0 z-50 flex items-center justify-center overlay"
         role="dialog" aria-modal="true" aria-label="Register StarPilot" @keydown.esc="registerOpen = false">
      <form class="bg-white rounded-lg shadow-xl p-6 w-96 max-w-full mx-4" @submit.prevent="register">
        <p class="font-bold">Register StarPilot</p>
        <p class="mt-2 text-sm text-gray-700">
          Type the 16-digit licence code from your StarPilot purchase. SP-Link registers it to
          {{ calcName }}, then downloads StarPilot and installs it.
        </p>
        <div class="flex mt-4 items-center">
          <input ref="code" v-model="code"
                 class="shadow appearance-none border rounded flex-grow py-2 px-3 text-gray-700 leading-tight tabular-nums focus:outline-none focus:shadow-outline"
                 type="text" inputmode="numeric" autocomplete="off" spellcheck="false"
                 placeholder="0000 0000 0000 0000" maxlength="23">
          <a href="#" class="ml-3 text-sm text-blue-600 whitespace-no-wrap" @click.prevent="buy">Buy a code</a>
        </div>
        <p v-if="code && !valid" class="mt-1 text-xs text-gray-600">{{ digits.length }} of 16 digits</p>
        <p v-if="message" class="mt-2 p-2 rounded bg-yellow-100 text-yellow-900 text-sm select-text">{{ message }}</p>
        <div class="flex justify-end mt-4">
          <button type="button" class="button gray-button mr-2" @click="registerOpen = false">Cancel</button>
          <button type="submit" class="button" :disabled="!valid">Register</button>
        </div>
      </form>
    </div>
  </span>
</template>

<script lang="ts">
import {Component, Prop, Vue} from 'vue-property-decorator';
import {open} from '@tauri-apps/api/shell';

// The StarPilot shopping cart page (the same page as StarPilot PC's Buy button).
const BUY_URL = 'https://www.starpath.com/catalog/software/1893.htm';

@Component
export default class StarPilotPanel extends Vue {
  @Prop({type: String, required: true}) private dev!: string;
  registerOpen = false;
  code = '';
  message = '';

  get calcName() {
    return this.$devices.devices[this.dev]?.info?.name || 'this calculator';
  }

  get digits() {
    return this.code.replace(/\D/g, '');
  }

  get valid() {
    return this.digits.length === 16 && this.digits.length === this.code.replace(/[\s-]/g, '').length;
  }

  buy() {
    open(BUY_URL);
  }

  openRegister() {
    this.code = '';
    this.message = '';
    this.registerOpen = true;
    this.$nextTick(() => (this.$refs.code as HTMLInputElement | undefined)?.focus());
  }

  register() {
    if (!this.valid) return;
    // M6/INSTALL: send the calculator's ID and this code to the registration server, then
    // download StarPilot and install it. Waiting on the server's details (nspire.cgi).
    this.message = "Registration isn't connected to the server yet in this test build.";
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
