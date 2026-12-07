import type { MachineRow, SecretValues } from '../types/index'

export interface SaveMachineInput {
  machine: MachineRow
  secrets?: SecretValues
}
