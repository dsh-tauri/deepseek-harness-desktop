import type { GetApiTauriExtensionRootsResponse, GetApiTauriExtensionSkillsResponse } from '../apis/index.type'

export type SkillRowView = Extract<GetApiTauriExtensionSkillsResponse, { skills: unknown }>['skills'][number]
export type RootRowView = GetApiTauriExtensionRootsResponse['roots'][number]
