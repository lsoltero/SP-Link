<template>
  <div class="flex flex-wrap min-h-full items-start content-start" @mousedown.exact="selected = []">
    <div class="mb-2 mx-1 w-24 flex flex-col items-center cursor-default" :class="{ selected: selected.includes(i) }"
         v-for="(file, i) in filteredFiles" :key="file.path" @mousedown.ctrl.stop="xorSelection(i)" @mousedown.shift.stop="shiftSelection(i)"
         @mousedown.exact.stop="pressItem(i, $event)" @dragstart.prevent
         :data-drop-folder="file.isDir ? file.path : null"
         @dblclick="file.isDir && $emit('nav', file.path)">
      <file-icon :path="file.path" :dir="file.isDir"/>
      <p class="mt-1 text-sm w-full text-center select-none break-words">{{ formatPath(file) }}</p>
    </div>
    <div v-if="drag && drag.moving" class="fixed z-50 pointer-events-none px-3 py-1 rounded bg-gray-800 text-white text-sm shadow"
         :style="{left: `${drag.x + 12}px`, top: `${drag.y + 12}px`}">
      {{ dragLabel }}
    </div>
  </div>
</template>

<script lang="ts">
import {Component, Prop, Vue, Watch} from 'vue-property-decorator';
import type {FileInfo} from './devices';
import FileIcon from "./FileIcon.vue";

@Component({
  components: {FileIcon}
})
export default class FileView extends Vue {
  @Prop({type: Array, default: () => ([])}) private files!: FileInfo[];
  @Prop({type: Boolean, default: false}) private showHidden!: boolean;
  selected: number[] = [];

  @Watch('selected', {deep: true, immediate: true})
  onSelect(selected: number[]) {
    this.$emit('select', selected.map(file => this.filteredFiles[file]));
  }

  @Watch('files')
  onFileChange() {
    this.selected = [];
  }

  get filteredFiles() {
    if (this.showHidden) return this.files;
    return this.files.filter(file => file.isDir || file.path.endsWith('.tns'));
  }

  formatPath({path, isDir}: FileInfo) {
    const name = path.split('/').pop() as string;
    if (this.showHidden || isDir) return name;
    return name.substring(0, name.length - 4);
  }

  // Dragging items onto a folder (or a breadcrumb) moves them there. Done with mouse events, not
  // HTML drag-and-drop, which the webview's file-drop handling can swallow. Drop targets are any
  // element with data-drop-folder="<folder path>".
  drag: { pressed: number; items: FileInfo[]; startX: number; startY: number; x: number; y: number; moving: boolean; target: HTMLElement | null } | null = null;

  pressItem(i: number, e: MouseEvent) {
    if (e.button !== 0) return;
    // Stop the webview's own drag of the icon image, which would swallow the mouse release.
    e.preventDefault();
    // Keep a multi-selection when pressing one of its items, so it can be dragged as a group.
    if (!this.selected.includes(i)) this.selected = [i];
    const items = this.selected.map(n => this.filteredFiles[n]).filter(Boolean);
    this.drag = {pressed: i, items, startX: e.clientX, startY: e.clientY, x: e.clientX, y: e.clientY, moving: false, target: null};
    window.addEventListener('mousemove', this.onDragMove);
    window.addEventListener('mouseup', this.onDragEnd);
    window.addEventListener('keydown', this.onDragKey);
  }

  onDragMove(e: MouseEvent) {
    const d = this.drag;
    if (!d) return;
    d.x = e.clientX;
    d.y = e.clientY;
    if (!d.moving && Math.hypot(d.x - d.startX, d.y - d.startY) < 6) return;
    d.moving = true;
    const el = (document.elementFromPoint(d.x, d.y) as HTMLElement | null)?.closest('[data-drop-folder]') as HTMLElement | null;
    const target = el && this.canDropInto(el.dataset.dropFolder as string) ? el : null;
    if (target !== d.target) {
      if (d.target) d.target.style.outline = '';
      if (target) target.style.outline = '2px solid #4d88e8';
      d.target = target;
    }
  }

  onDragEnd() {
    const d = this.drag;
    this.stopDrag();
    if (!d) return;
    if (!d.moving) {
      // A plain click on an item of a multi-selection selects just that item.
      if (d.items.length > 1) this.selected = [d.pressed];
      return;
    }
    if (d.target) this.$emit('move', {files: d.items, dest: d.target.dataset.dropFolder as string});
  }

  onDragKey(e: KeyboardEvent) {
    if (e.key === 'Escape') this.stopDrag();
  }

  stopDrag() {
    if (this.drag?.target) this.drag.target.style.outline = '';
    this.drag = null;
    window.removeEventListener('mousemove', this.onDragMove);
    window.removeEventListener('mouseup', this.onDragEnd);
    window.removeEventListener('keydown', this.onDragKey);
  }

  beforeDestroy() {
    this.stopDrag();
  }

  // Not onto one of the dragged items, into its own subfolder, or back into the folder it is in.
  canDropInto(dest: string) {
    return !!this.drag && this.drag.items.every(f => {
      const parent = f.path.substring(0, f.path.lastIndexOf('/'));
      return dest !== f.path && !dest.startsWith(`${f.path}/`) && dest !== parent;
    });
  }

  get dragLabel() {
    const items = this.drag?.items || [];
    const what = items.length === 1 ? this.formatPath(items[0]) : `${items.length} items`;
    const dest = this.drag?.target?.dataset.dropFolder;
    return dest === undefined ? `Move ${what}` : `Move ${what} to ${dest.split('/').pop() || 'Home'}`;
  }

  xorSelection(i: number) {
    if (this.selected.includes(i)) this.selected = this.selected.filter(num => num !== i);
    else this.selected.push(i);
  }

  shiftSelection(item: number) {
    const lastSelected = this.selected[this.selected.length-1];
    if(lastSelected === undefined) {
      this.selected.push(item);
      return;
    }
    const [lower, upper] = item > lastSelected ? [lastSelected, item] : [item, lastSelected];
    for(let i = lower; i <= upper; i++) {
      if (!this.selected.includes(i))this.selected.push(i);
    }
  }
}
</script>

<style scoped lang="scss">
.selected {
  background-color: #4d88e8;
  @apply rounded;
  p {
    @apply text-white;
  }
}
</style>
