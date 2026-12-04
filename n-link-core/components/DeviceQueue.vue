<template>
  <div>
    <progress-dialog v-if="transfer" :title="transfer.title" :percent="transfer.percent"
                     :detail="transfer.detail" :note="transfer.note" :warning="transfer.warning"/>
    <el-popover width="300" popper-class="focus:outline-none">
      <div>
        <div v-if="!queue.length">
          Nothing to do
        </div>
        <div v-for="(item, i) in queue" :key="item.id" class="flex items-center">
          <div class="min-w-0 flex-grow">
            <p class="truncate">{{ item.desc }}</p>
            <div v-if="i === 0 && device.progress">
              <small class="block tabular-nums">
                {{ (100 - device.progress.remaining / device.progress.total * 100).toFixed(1) }}%
              </small>
              <div class="mb-2 bg-gray-300 rounded-full">
                <div :style="{width: `${100-device.progress.remaining/device.progress.total * 100}%`}"
                     class="bg-teal-400 py-1 rounded-full"/>
              </div>
            </div>
          </div>
          <div class="ml-2 flex-shrink-0">
            <button class="focus:outline-none" :disabled="i===0" :class="i===0 && 'cursor-not-allowed'"
                    @click="device.queue.splice(i, 1)">
              <img src="~feather-icons/dist/icons/x-circle.svg" :class="i===0 && 'opacity-25'"/>
            </button>
          </div>
        </div>
      </div>
      <svg slot="reference" viewBox="-1 -1 2 2" class="circle focus:outline-none">
        <circle r="1" class="bg"/>
        <path class="fg" :d="pathData"/>
      </svg>
    </el-popover>
  </div>
</template>

<script lang="ts">
import {Component, Prop, Vue, Watch} from 'vue-property-decorator';
import ElPopover from 'element-ui/packages/popover/src/main.vue';
import 'element-ui/lib/theme-chalk/popover.css';
import type {Cmd, Device} from "./devices";
import ProgressDialog from './ProgressDialog.vue';
import fileSize from 'filesize';

// No progress for this long during a transfer: say the calculator may have stopped answering.
const STALL_MS = 30000;

function isTransfer(cmd?: Cmd) {
  return !!cmd && (cmd.action === 'download' || cmd.action === 'upload' || cmd.action === 'uploadOs');
}

function getCoordinatesForPercent(percent: number) {
  const x = Math.cos(2 * Math.PI * percent);
  const y = Math.sin(2 * Math.PI * percent);

  return [x, y];
}

function trimPath(path: string) {
  return path.split(/[\\/]/).pop() as string;
}

@Component({components: {ElPopover, ProgressDialog}})
export default class FileView extends Vue {
  @Prop({type: Object, required: true}) private device!: Device;
  now = Date.now();
  lastChange = Date.now();
  timer?: number;

  mounted() {
    this.timer = window.setInterval(() => this.now = Date.now(), 1000);
  }

  beforeDestroy() {
    window.clearInterval(this.timer);
  }

  // Any progress, or the next item starting, counts as the calculator still answering.
  @Watch('device.progress', {deep: true})
  @Watch('currentId')
  onActivity() {
    this.lastChange = Date.now();
  }

  get currentId() {
    return this.device.queue?.[0]?.id;
  }

  // The blocking popup shown while a file or OS is being transferred (M3).
  get transfer() {
    const cmd = this.device.queue?.[0];
    if (!this.device.running || !cmd || !isTransfer(cmd)) return null;
    const p = this.device.progress && this.device.progress.total > 0 ? this.device.progress : null;
    const percent = p ? (1 - p.remaining / p.total) * 100 : null;
    let title = '';
    if (cmd.action === 'download') title = `Downloading ${trimPath(cmd.path[0])}`;
    else if (cmd.action === 'upload') title = `Uploading ${'src' in cmd ? trimPath(cmd.src) : cmd.file.name}`;
    else title = 'Sending the new OS to the calculator';
    const detail = p ? `${fileSize(p.total - p.remaining, {round: 1})} of ${fileSize(p.total, {round: 1})}` : 'Starting…';
    const more = (this.device.queue || []).slice(1).filter(isTransfer).length;
    let note = more ? `${more} more file${more === 1 ? '' : 's'} after this one.` : '';
    if (cmd.action === 'uploadOs') note = 'Do not unplug the calculator until it has restarted.';
    const warning = this.now - this.lastChange > STALL_MS
        ? 'No progress for 30 seconds. If it stays stuck, unplug the calculator and plug it back in.' : '';
    return {title, percent, detail, note, warning};
  }

  get pathData() {
    const {progress, queue} = this.device;
    const length = (queue?.length || 0);
    let percent = progress ? (1 - progress.remaining / progress.total) : 1 / (length);
    if (!Number.isFinite(percent)) percent = 0;

    const [startX, startY] = getCoordinatesForPercent(0);
    const [endX, endY] = getCoordinatesForPercent(percent);

    const largeArcFlag = percent > .5 ? 1 : 0;
    return [
      `M ${startX} ${startY}`,
      `A 1 1 0 ${largeArcFlag} 1 ${endX} ${endY}`,
      `L 0 0`,
    ].join(' ');
  }

  get queue() {
    if (!this.device.queue) return [];
    return this.device.queue.map(item => {
      let desc = '';
      if (item.action === 'download') desc = `Download ${trimPath(item.path[0])}`;
      else if (item.action === 'upload') desc = `Upload ${'src' in item ? trimPath(item.src) : item.file.name}`;
      else if (item.action === 'uploadOs') desc = 'Upload OS';
      else if (item.action === 'deleteFile') desc = `Delete file ${item.path}`;
      else if (item.action === 'deleteDir') desc = `Delete directory ${item.path}`;
      else if (item.action === 'createDir') desc = `Create directory ${item.path}`;
      else if (item.action === 'copy') desc = `Copy file ${item.src} to ${item.dest}`;
      else if (item.action === 'move') desc = `Move file ${item.src} to ${item.dest}`;
      return {
        desc,
      };
    });
  }
}
</script>

<style scoped lang="scss">
.circle {
  width: 32px;
  height: 32px;
  transform: rotate(-90deg);

  .bg {
    fill: theme('colors.gray.200');
  }

  .fg {
    fill: theme('colors.gray.800');
  }
}
</style>
