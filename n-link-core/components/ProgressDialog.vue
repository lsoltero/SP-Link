<template>
  <div class="fixed inset-0 z-50 flex items-center justify-center overlay" role="dialog" aria-modal="true"
       :aria-label="title">
    <div class="bg-white rounded-lg shadow-xl p-6 w-96 max-w-full mx-4">
      <p class="font-bold truncate" :title="title">{{ title }}</p>
      <p class="mt-1 text-4xl tabular-nums text-center">
        {{ percent === null ? '…' : `${Math.floor(percent)}%` }}
      </p>
      <div class="mt-2 bg-gray-300 rounded-full overflow-hidden">
        <div class="bg-blue-500 py-1 rounded-full bar" :style="{width: `${percent === null ? 0 : percent}%`}"/>
      </div>
      <p v-if="detail" class="mt-2 text-sm text-gray-700 tabular-nums">{{ detail }}</p>
      <p v-if="note" class="mt-2 text-sm text-gray-700">{{ note }}</p>
      <p v-if="warning" class="mt-2 p-2 rounded bg-red-100 text-red-800 text-sm">{{ warning }}</p>
    </div>
  </div>
</template>

<script lang="ts">
import {Component, Prop, Vue} from 'vue-property-decorator';

// A blocking progress popup. Generic: percent is 0-100, or null while it is not known yet.
@Component
export default class ProgressDialog extends Vue {
  @Prop({type: String, required: true}) private title!: string;
  @Prop({type: Number, default: null}) private percent!: number | null;
  @Prop({type: String, default: ''}) private detail!: string;
  @Prop({type: String, default: ''}) private note!: string;
  @Prop({type: String, default: ''}) private warning!: string;
}
</script>

<style scoped lang="scss">
.overlay {
  background: rgba(0, 0, 0, 0.4);
}

.bar {
  transition: width 0.2s linear;
}
</style>
