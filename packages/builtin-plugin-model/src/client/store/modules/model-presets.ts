import type { PresetTable } from '../../../shared/model-presets'
import { defineStore } from 'dsh-ti/client'

export const modelPresets = defineStore({
  state: () => ({ table: {} as PresetTable }),
  actions: {
    setTable(next: PresetTable) {
      this.table = next
    },
  },
})
