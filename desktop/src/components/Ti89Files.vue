<template>
  <div class="ti89-files h-full flex flex-col relative">
    <div class="flex flex-row items-center border-b px-4 py-2 gap-2 flex-wrap">
      <button class="tool" :disabled="busy" :title="`Send .${family}* files to the folder ${folder}`" @click="sendFiles">Send to {{ folder }}…</button>
      <button class="tool" :disabled="busy" @click="newFolderOpen = !newFolderOpen">New folder</button>
      <button class="tool" :disabled="busy || !canDeleteFolder" :title="deleteFolderTip" @click="confirmFolder = folder">Delete folder</button>
      <button class="tool" :disabled="busy || !selected.length" title="Save the selected variables on this computer" @click="download">Download{{ selected.length ? ` ${selected.length}` : '' }}</button>
      <button class="tool" :disabled="busy || !selected.length" @click="confirmDelete = true">Delete</button>
      <label class="ml-auto text-sm text-gray-700 flex items-center gap-1"
             title="Send variables to the archive (flash), where they survive a reset and an OS update">
        <input v-model="archive" type="checkbox"> Send to archive
      </label>
    </div>

    <form v-if="newFolderOpen" class="flex items-center gap-2 px-4 py-2 border-b" @submit.prevent="newFolder">
      <input ref="folderName" v-model="folderName" maxlength="8" placeholder="Folder name"
             class="shadow appearance-none border rounded py-1 px-2 text-gray-700 focus:outline-none">
      <button class="tool" type="submit" :disabled="busy || !folderName">Create</button>
      <button class="tool gray" type="button" @click="newFolderOpen = false">Cancel</button>
    </form>

    <div v-if="confirmDelete" class="flex items-center gap-2 px-4 py-2 border-b bg-red-50">
      <span class="text-sm">Delete {{ selected.length }} variable{{ selected.length === 1 ? '' : 's' }} from the calculator?</span>
      <button class="tool red" :disabled="busy" @click="remove">Delete</button>
      <button class="tool gray" @click="confirmDelete = false">Cancel</button>
    </div>

    <div v-if="confirmFolder" class="flex items-center gap-2 px-4 py-2 border-b bg-red-50">
      <span class="text-sm">Delete the empty folder {{ confirmFolder }} from the calculator?</span>
      <button class="tool red" :disabled="busy" @click="removeFolder">Delete</button>
      <button class="tool gray" @click="confirmFolder = ''">Cancel</button>
    </div>

    <p v-if="message" class="mx-4 mt-2 p-2 rounded bg-red-100 text-red-800 text-sm select-text whitespace-pre-wrap">{{ message }}</p>
    <p v-if="note" class="mx-4 mt-2 p-2 rounded bg-green-100 text-green-900 text-sm select-text">{{ note }}</p>
    <p v-if="busy && !progress" class="mx-4 mt-2 text-sm text-gray-700">{{ busyText }}</p>

    <div class="flex flex-row flex-grow overflow-hidden">
      <ul class="w-40 flex-shrink-0 border-r overflow-auto py-2">
        <li v-for="f in folders" :key="f.name"
            :class="['px-3 py-1 cursor-pointer text-sm', f.name === folder ? 'bg-blue-100 font-bold' : '']"
            @click="folder = f.name; selected = []; confirmFolder = ''">
          {{ f.name }} <span class="text-gray-500">({{ f.count }})</span>
        </li>
      </ul>
      <div class="flex-grow overflow-auto">
        <table class="w-full text-sm">
          <thead>
            <tr class="text-left text-gray-600">
              <th class="px-3 py-1">Name</th>
              <th class="px-3 py-1">Type</th>
              <th class="px-3 py-1 text-right">Size</th>
              <th class="px-3 py-1">Where</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="v in variables" :key="v.folder + '\\' + v.name"
                :class="['cursor-pointer', isSelected(v) ? 'bg-blue-100' : 'hover:bg-gray-100']"
                @click="toggle(v, $event)">
              <td class="px-3 py-1 select-text"><span class="inline-block w-3" :title="v.archived ? 'In flash (archived)' : ''">{{ v.archived ? '*' : '' }}</span>{{ v.name }}<span class="text-gray-500">.{{ ext(v.typ) }}</span></td>
              <td class="px-3 py-1">{{ typeName(v.typ) }}</td>
              <td class="px-3 py-1 text-right">{{ formatSize(v.size) }}</td>
              <td class="px-3 py-1">{{ v.archived ? 'Archive' : 'RAM' }}{{ v.locked ? ', locked' : '' }}</td>
            </tr>
          </tbody>
        </table>
        <p v-if="!busy && loaded && !variables.length" class="p-4 text-gray-500 text-sm">This folder is empty.</p>
      </div>
    </div>

    <div v-if="dropHover" class="absolute inset-0 flex flex-col items-center justify-center drop-overlay pointer-events-none">
      <p class="text-xl font-bold">Drop to send to {{ folder || 'the calculator' }}</p>
      <p class="text-sm">A .tig file's variables go to their own folders.</p>
    </div>

    <progress-dialog v-if="progress" :title="progressTitle" :percent="percent" :detail="progressDetail"
                     :note="progressNote"/>
  </div>
</template>

<script lang="ts">
import {Component, Prop, Vue, Watch} from 'vue-property-decorator';
import {invoke} from '@tauri-apps/api/tauri';
import {listen} from '@tauri-apps/api/event';
import {open as openDialog} from '@tauri-apps/api/dialog';
import fileSize from 'filesize';
import ProgressDialog from 'n-link-core/components/ProgressDialog.vue';
import type devices from '@/components/devices';
import type {Ti89Entry, Ti89Info} from '@/components/devices';

const FOLDER = 0x1F;
// src-tauri/src/ti89/files.rs type_info, after TiLP's types68k.cc.
const TYPES: Record<number, [string, string]> = {
  0x00: ['Expression', '89e'], 0x04: ['List', '89l'], 0x06: ['Matrix', '89m'], 0x0A: ['Data', '89c'],
  0x0B: ['Text', '89t'], 0x0C: ['String', '89s'], 0x0D: ['GDB', '89d'], 0x0E: ['Figure', '89a'],
  0x10: ['Picture', '89i'], 0x12: ['Program', '89p'], 0x13: ['Function', '89f'], 0x14: ['Macro', '89x'],
  0x1C: ['Other', '89y'], 0x1D: ['Backup', '89g'], 0x21: ['Asm program', '89z'], 0x24: ['Application', '89k'],
};

// The TI-89 Titanium's folders and variables, with sending, downloading, deleting and new
// folders. Transfers need the calculator on its HOME screen; the backend's message says so.
// A transfer's progress (the backend's "ti89Progress" events, kept on the device) shows in a
// progress dialog, whether it started here or in Register.
@Component({components: {ProgressDialog}})
export default class Ti89Files extends Vue {
  @Prop({type: String, required: true}) private dev!: string;
  entries: Ti89Entry[] = [];
  folder = 'main';
  selected: Ti89Entry[] = [];
  loaded = false;
  busy = false;
  busyText = '';
  message = '';
  note = '';
  archive = false;
  newFolderOpen = false;
  folderName = '';
  confirmDelete = false;
  confirmFolder = '';
  dropHover = false;
  stops: (() => void)[] = [];

  get devId() {
    const [busNumber, address] = this.dev.split(':').map(Number);
    return {busNumber, address};
  }

  get device() {
    return this.$devices.devices[this.dev];
  }

  get progress() {
    return this.device?.ti89Progress;
  }

  get progressTitle() {
    return this.progress?.title || this.busyText || 'Working…';
  }

  get percent() {
    const p = this.progress;
    return p && p.total ? Math.min(100, (p.done / p.total) * 100) : null;
  }

  // On the cable, replacing archived variables can make the calculator ask whether to
  // garbage-collect its archive; the transfer waits for the answer (src-tauri/src/ti89/dbus.rs).
  get progressNote() {
    const note = 'Keep the calculator on its HOME screen, with StarPilot-89 quit, until this finishes.';
    return this.device?.ti89Info?.cable
      ? `${note} If the calculator asks about garbage collection, press ENTER on the calculator to answer Yes.`
      : note;
  }

  get progressDetail() {
    const p = this.progress;
    if (!p) return '';
    if (!p.total) return p.name;
    return `${p.name}   ${fileSize(p.done)} of ${fileSize(p.total)}`;
  }

  // Register (StarPilotPanel) bumps listVersion when it has sent StarPilot-89, and Refresh
  // (Ti89Panel) on the cable, where another calculator may be on it now.
  @Watch('device.listVersion')
  onListVersion() {
    if (!this.busy) this.run('Reading the calculator…', async () => undefined);
  }

  get folders() {
    const counts: Record<string, number> = {};
    for (const e of this.entries) {
      if (e.typ === FOLDER) counts[e.name] = counts[e.name] || 0;
      else counts[e.folder] = (counts[e.folder] || 0) + 1;
    }
    return Object.keys(counts).sort((a, b) => a.localeCompare(b)).map(name => ({name, count: counts[name]}));
  }

  get variables() {
    return this.entries
        .filter(e => e.typ !== FOLDER && e.folder === this.folder)
        .sort((a, b) => a.name.localeCompare(b.name));
  }

  // Only an empty folder can be deleted, and never main.
  get canDeleteFolder() {
    return this.loaded && this.folder !== 'main' && this.folders.some(f => f.name === this.folder && !f.count);
  }

  get deleteFolderTip() {
    if (this.folder === 'main') return 'The calculator needs its main folder';
    return this.canDeleteFolder ? `Delete the empty folder ${this.folder}` : 'Only an empty folder can be deleted: delete its variables first';
  }

  typeName(t: number) {
    return TYPES[t]?.[0] || `Type ${t}`;
  }

  ext(t: number) {
    return (TYPES[t]?.[1] || '89?').replace(/^89/, this.family);
  }

  // The calculator's files' endings: .89p, or on the cable .9xp (TI-92 Plus) or .v2p (Voyage 200).
  get family() {
    return this.device?.ti89Info?.family || '89';
  }

  formatSize(n: number) {
    return fileSize(n || 0);
  }

  isSelected(v: Ti89Entry) {
    return this.selected.includes(v);
  }

  toggle(v: Ti89Entry, e: MouseEvent) {
    if (e.metaKey || e.ctrlKey || e.shiftKey) {
      this.selected = this.isSelected(v) ? this.selected.filter(s => s !== v) : [...this.selected, v];
    } else {
      this.selected = this.isSelected(v) && this.selected.length === 1 ? [] : [v];
    }
    this.confirmDelete = false;
  }

  // Run a calculator operation: one at a time, with its error shown, then the listing and
  // the info read again.
  async run(text: string, op: () => Promise<void>) {
    if (this.busy) return;
    this.busy = true;
    this.busyText = text;
    this.message = '';
    this.note = '';
    try {
      await op();
    } catch (e) {
      console.error(e);
      this.message = typeof e === 'string' ? e : String(e);
    }
    if (this.device?.ti89Progress) this.$delete(this.device, 'ti89Progress');
    try {
      await this.reload();
    } catch (e) {
      console.error(e);
    }
    this.busy = false;
  }

  async reload() {
    this.entries = await invoke('ti89_list', this.devId) as Ti89Entry[];
    this.selected = [];
    this.loaded = true;
    if (!this.folders.some(f => f.name === this.folder) && this.folders.length) this.folder = this.folders[0].name;
    const info = await invoke('ti89_info', this.devId) as Ti89Info;
    (this.$devices as typeof devices).ti89Answered(this.dev, info);
  }

  async send(paths: string[]) {
    if (!paths.length) return;
    await this.run(`Sending ${paths.length} file${paths.length === 1 ? '' : 's'} to the calculator`, async () => {
      const report = await invoke('ti89_send', {...this.devId, folder: this.folder, paths, archive: this.archive}) as
          { sent: string[]; skipped: string[] };
      const folders = [...new Set(report.sent.map(s => s.split('\\')[0]))];
      const parts = [`Sent ${report.sent.length} variable${report.sent.length === 1 ? '' : 's'}` +
      (folders.length ? ` to ${folders.join(', ')}.` : '.')];
      if (report.skipped.length) parts.push(`Skipped (not TI-89 variables): ${report.skipped.join(', ')}.`);
      this.note = parts.join(' ');
    });
  }

  // The cable also takes the TI-92 Plus's and Voyage 200's files.
  get sendExtensions() {
    const ends = ['e', 'l', 'm', 'c', 't', 's', 'd', 'a', 'i', 'p', 'f', 'x', 'y', 'z'];
    const families = this.device?.ti89Info?.cable ? ['89', '9x', 'v2'] : ['89'];
    return [...families.flatMap(f => ends.map(e => f + e)), 'tig'];
  }

  async sendFiles() {
    const files = await openDialog({
      multiple: true,
      filters: [{name: 'TI-89 variables', extensions: this.sendExtensions}],
    }) as string[] | string | null;
    if (!files) return;
    await this.send(Array.isArray(files) ? files : [files]);
  }

  async download() {
    const dir = await openDialog({directory: true}) as string | null;
    if (!dir) return;
    const vars = this.selected.map(v => ({folder: v.folder, name: v.name, typ: v.typ, archived: v.archived, size: v.size}));
    await this.run(`Downloading ${vars.length} variable${vars.length === 1 ? '' : 's'}`, async () => {
      const names = await invoke('ti89_file_names', {...this.devId, vars}) as string[];
      const answers = await (this.$devices as typeof devices).askReplace(dir, names);
      const wanted = vars.map((v, i) => ({...v, file: names[i], replace: answers[i] === 'replace'}))
          .filter((_, i) => answers[i] !== 'skip');
      if (wanted.length) await invoke('ti89_download', {...this.devId, vars: wanted, dir});
      const skipped = vars.length - wanted.length;
      this.note = (wanted.length ? `Downloaded ${wanted.length} variable${wanted.length === 1 ? '' : 's'} to ${dir}.` : 'Nothing downloaded.') +
          (skipped ? ` Skipped ${skipped} already there.` : '');
    });
  }

  async remove() {
    const vars = [...this.selected];
    this.confirmDelete = false;
    await this.run(`Deleting ${vars.length} variable${vars.length === 1 ? '' : 's'}…`, async () => {
      for (const v of vars) {
        await invoke('ti89_delete', {...this.devId, folder: v.folder, name: v.name, typ: v.typ});
      }
    });
  }

  async removeFolder() {
    const name = this.confirmFolder;
    this.confirmFolder = '';
    await this.run(`Deleting ${name}…`, async () => {
      await invoke('ti89_delete_folder', {...this.devId, name});
      this.folder = 'main';
    });
  }

  async newFolder() {
    const name = this.folderName.trim();
    await this.run(`Creating ${name}…`, async () => {
      await invoke('ti89_new_folder', {...this.devId, name});
      this.newFolderOpen = false;
      this.folderName = '';
      this.folder = name.toLowerCase();
    });
  }

  @Watch('newFolderOpen')
  onNewFolder(open: boolean) {
    if (open) this.$nextTick(() => (this.$refs.folderName as HTMLInputElement | undefined)?.focus());
  }

  async mounted() {
    await this.run('Reading the calculator…', async () => undefined);
    // Files dropped onto the window from the computer (Tauri's events: the page gets no HTML
    // drop events for them).
    this.stops = await Promise.all([
      listen('tauri://file-drop-hover', () => (this.dropHover = true)),
      listen('tauri://file-drop-cancelled', () => (this.dropHover = false)),
      listen('tauri://file-drop', e => {
        this.dropHover = false;
        this.send(e.payload as string[]);
      }),
    ]);
  }

  beforeDestroy() {
    this.stops.forEach(stop => stop());
  }
}
</script>

<style scoped lang="scss">
.tool {
  @apply bg-blue-500 text-white rounded px-3 py-1 text-sm font-bold;
  &:disabled {
    cursor: not-allowed;
    opacity: 0.5;
  }

  &.gray {
    @apply bg-gray-400 text-gray-800;
  }

  &.red {
    @apply bg-red-600;
  }
}

.drop-overlay {
  background: rgba(59, 130, 246, 0.15);
  border: 3px dashed rgb(59, 130, 246);
}
</style>
