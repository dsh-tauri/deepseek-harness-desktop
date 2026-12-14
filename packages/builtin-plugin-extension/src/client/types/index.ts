import type { GetApiTauriExtensionSkillsResponse } from '../apis/index.type'

export type SkillRowView = Extract<GetApiTauriExtensionSkillsResponse, { skills: unknown }>['skills'][number]
