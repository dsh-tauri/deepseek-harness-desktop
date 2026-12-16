import type { ReactElement } from 'react'
import type { Translate } from '../locales/index.types'
import type { RootRowView, SkillRowView } from '../types'
import { Action, ArrowRotateRight, Button, Card, Checkbox, Field, FolderOpen, GraduationCap, Icon, Input, LogoGithub, Modal, Pill, Plus, SegmentedControl, Switch, Tag, Text, Textarea, Toast, TrashBin, TriangleExclamation as Warning } from 'dsh-tauri-ui/client'
import { orderBy, uniq } from 'dsh-tauri/client'
import { useEffect, useMemo, useState } from 'react'
import { deleteRoots, deleteSkill, getRoots, getSkill, getSkills, postOpenDir, postRoots, postSkill, postSkillPolicy, postSkillsRefresh } from '../apis'
import { MarkdownPreview } from '../components/markdown'
import { IMPORT_REFRESH_DELAYS_MS, SKILL_REFRESH_INTERVAL_MS, SKILL_REFRESH_TIMEOUT_MS, SOURCE_LOCALE_KEYS } from '../constants'
import { useTimers } from '../hooks/use-timers'
import { failText } from './outcome.utils'
import { isInteractiveTarget, matchesRootQuery, matchesSkillQuery, normalizeRepository, policyTag, skillKey } from './skills-tab.utils'

const headerButton = 'w-full! h-[32px]! px-[12px]! rounded-md! text-[13px]! leading-[20px]! font-normal! gap-[4px]!'
const gridListClass = 'grid grid-cols-2 max-[680px]:grid-cols-1 gap-[12px]'
const REPOS_FILTER = 'repos'

export interface SkillEditorState {
  mode: 'edit' | 'view'
  name: string
  description: string
  whenToUse: string
  modelInvocable: boolean
  userInvocable: boolean
  content: string
}

export type OpenTarget = { target: 'user-skills' } | { target: 'skill', name: string } | { target: 'root', id: string }

type DeleteConfirm
  = | { kind: 'skills', names: string[] }
    | { kind: 'roots', items: RootRowView[] }

export interface SkillsTabProps {
  t: Translate
  createSkill: () => Promise<void>
}

export function SkillsTab({ t, createSkill }: SkillsTabProps): ReactElement {
  const [skills, setSkills] = useState<SkillRowView[] | null>(null)
  const [roots, setRoots] = useState<RootRowView[] | null>(null)
  const [editor, setEditor] = useState<SkillEditorState | null>(null)
  const [preview, setPreview] = useState(false)
  const [confirm, setConfirm] = useState<DeleteConfirm | null>(null)
  const [selectionMode, setSelectionMode] = useState(false)
  const [selectedSkillKeys, setSelectedSkillKeys] = useState<string[]>([])
  const [selectedRootIds, setSelectedRootIds] = useState<string[]>([])
  const [busy, setBusy] = useState(false)
  const [toast, setToast] = useState<{ text: string, seq: number } | null>(null)
  const [formError, setFormError] = useState<string | null>(null)
  const [reload, setReload] = useState(0)
  const [query, setQuery] = useState('')
  const [sourceFilter, setSourceFilter] = useState('all')
  const [importOpen, setImportOpen] = useState(false)
  const [repositoryUrl, setRepositoryUrl] = useState('')
  const { mounted, later } = useTimers()

  useEffect(() => {
    let current = true
    void getSkills().then(
      (body) => {
        if (current) {
          if ('error' in body) {
            setSkills([])
            setToast({ text: failText(t, new Error(body.error)), seq: Date.now() })
            return
          }
          setSkills(body.skills)
        }
      },
      (error: unknown) => {
        if (current) {
          setSkills([])
          setToast({ text: failText(t, error), seq: Date.now() })
        }
      },
    )
    void getRoots().then(
      (body) => {
        if (current) {
          if ('error' in body && typeof body.error === 'string') {
            setRoots([])
            setToast({ text: failText(t, new Error(body.error)), seq: Date.now() })
            return
          }
          setRoots(Array.isArray(body.roots) ? body.roots : [])
        }
      },
      (error: unknown) => {
        if (current) {
          setRoots([])
          setToast({ text: failText(t, error), seq: Date.now() })
        }
      },
    )
    return () => {
      current = false
    }
  }, [reload, t])

  const loadRoots = async (): Promise<void> => {
    try {
      const body = await getRoots()
      if (!mounted.current)
        return
      if ('error' in body && typeof body.error === 'string')
        throw new Error(body.error)
      setRoots(Array.isArray(body.roots) ? body.roots : [])
    }
    catch (error) {
      if (mounted.current)
        setToast({ text: failText(t, error), seq: Date.now() })
    }
  }

  const refreshSkillsNow = async (): Promise<SkillRowView[] | null> => {
    try {
      const body = await postSkillsRefresh()
      if ('error' in body)
        throw new Error(body.error)
      if (mounted.current)
        setSkills(body.skills)
      return body.skills
    }
    catch {
      const body = await getSkills()
      if ('error' in body)
        throw new Error(body.error)
      if (mounted.current)
        setSkills(body.skills)
      return body.skills
    }
  }

  const doRefresh = async (): Promise<void> => {
    setBusy(true)
    try {
      await Promise.all([
        postSkillsRefresh().then((body) => {
          if ('error' in body)
            throw new Error(body.error)
          if (mounted.current)
            setSkills(body.skills)
        }).catch(() => {
          if (mounted.current)
            setReload(value => value + 1)
        }),
        loadRoots(),
      ])
    }
    finally {
      if (mounted.current)
        setBusy(false)
    }
  }

  const refreshUntil = (predicate: (rows: SkillRowView[]) => boolean): void => {
    const deadline = Date.now() + SKILL_REFRESH_TIMEOUT_MS
    const tick = (): void => {
      if (Date.now() > deadline)
        return
      later(() => void getSkills().then((body) => {
        if (!mounted.current)
          return
        if ('error' in body) {
          tick()
          return
        }
        setSkills(body.skills)
        if (!predicate(body.skills))
          tick()
      }, tick), SKILL_REFRESH_INTERVAL_MS)
    }
    tick()
  }

  const openExisting = async (skill: SkillRowView): Promise<void> => {
    setBusy(true)
    try {
      const body = await getSkill({ name: skill.name })
      if ('error' in body)
        throw new Error(body.error)
      setPreview(!skill.editable)
      setEditor({ mode: skill.editable ? 'edit' : 'view', name: skill.name, description: skill.description, whenToUse: skill.whenToUse ?? '', modelInvocable: skill.invocation.modelInvocable, userInvocable: skill.invocation.userInvocable, content: body.content })
    }
    catch (error) { setToast({ text: failText(t, error), seq: Date.now() }) }
    finally { setBusy(false) }
  }

  const doSave = async (): Promise<void> => {
    if (editor === null)
      return
    const name = editor.name.trim()
    setBusy(true)
    setFormError(null)
    try {
      await postSkill({ name: editor.name.trim(), description: editor.description, whenToUse: editor.whenToUse.trim() || undefined, modelInvocable: editor.modelInvocable, userInvocable: editor.userInvocable, content: editor.content })
      setEditor(null)
      refreshUntil(rows => rows.some(row => row.name === name))
    }
    catch (error) { setFormError(error instanceof Error ? error.message : String(error)) }
    finally { setBusy(false) }
  }

  const doConfirmDelete = async (): Promise<void> => {
    if (confirm === null)
      return
    const active = confirm
    setBusy(true)
    try {
      if (active.kind === 'skills') {
        const removableSet = new Set((skills ?? []).filter(skill => skill.removable).map(skill => skill.name))
        const targets = active.names.filter(name => removableSet.has(name))
        const deleted: string[] = []
        let firstError: unknown = null
        for (const name of targets) {
          try {
            const body = await deleteSkill({ name })
            if ('error' in body && body.error)
              throw new Error(body.error)
            if ('ok' in body && !body.ok)
              throw new Error(t('failed'))
            deleted.push(name)
          }
          catch (error) {
            firstError ??= error
          }
        }
        if (deleted.length > 0) {
          const deletedSet = new Set(deleted)
          setSelectedSkillKeys(keys => keys.filter(key => !deletedSet.has(key.slice(key.indexOf('/') + 1))))
          const refreshed = await refreshSkillsNow().catch(() => null)
          if (refreshed === null || deleted.some(name => refreshed.some(row => row.name === name)))
            refreshUntil(rows => deleted.every(name => !rows.some(row => row.name === name)))
        }
        if (firstError !== null) {
          setToast({ text: failText(t, firstError), seq: Date.now() })
        }
        else if (selectionMode) {
          setSelectionMode(false)
          setSelectedSkillKeys([])
        }
      }
      else {
        const deletedIds: string[] = []
        let firstError: unknown = null
        for (const item of active.items) {
          try {
            const body = await deleteRoots({ id: item.id })
            if ('error' in body && body.error)
              throw new Error(body.error)
            if ('ok' in body && !body.ok)
              throw new Error(t('failed'))
            deletedIds.push(item.id)
          }
          catch (error) {
            firstError ??= error
          }
        }
        if (deletedIds.length > 0) {
          const deletedIdSet = new Set(deletedIds)
          setSelectedRootIds(ids => ids.filter(id => !deletedIdSet.has(id)))
          await Promise.all([
            loadRoots(),
            refreshSkillsNow().catch(() => undefined),
          ])
        }
        if (firstError !== null) {
          setToast({ text: failText(t, firstError), seq: Date.now() })
        }
        else if (selectionMode) {
          setSelectionMode(false)
          setSelectedRootIds([])
        }
      }
    }
    finally {
      if (mounted.current) {
        setBusy(false)
        setConfirm(null)
      }
    }
  }

  const doToggle = async (skill: SkillRowView): Promise<void> => {
    const enabled = skill.invocation.modelInvocable || skill.invocation.userInvocable
    setBusy(true)
    try {
      await postSkillPolicy({ name: skill.name, enabled: !enabled })
      refreshUntil((rows) => {
        const row = rows.find(item => item.name === skill.name)
        return row !== undefined && row.invocation.modelInvocable === !enabled && row.invocation.userInvocable === !enabled
      })
    }
    catch (error) { setToast({ text: failText(t, error), seq: Date.now() }) }
    finally { setBusy(false) }
  }

  const doOpen = async (target: OpenTarget): Promise<void> => {
    try {
      await postOpenDir(target)
    }
    catch (error) { setToast({ text: failText(t, error), seq: Date.now() }) }
  }

  const doCreate = async (): Promise<void> => {
    setBusy(true)
    try {
      await createSkill()
    }
    catch (error) { setToast({ text: `${t('skillCreatorFailed')}: ${error instanceof Error ? error.message : String(error)}`, seq: Date.now() }) }
    finally {
      if (mounted.current)
        setBusy(false)
    }
  }

  const doImport = async (): Promise<void> => {
    const url = normalizeRepository(repositoryUrl)
    if (url === null) {
      setFormError(t('importRepositoryInvalid'))
      return
    }
    setBusy(true)
    setFormError(null)
    try {
      await postRoots({ kind: 'git', url })
      setImportOpen(false)
      setRepositoryUrl('')
      await loadRoots()
      for (const delay of IMPORT_REFRESH_DELAYS_MS) {
        await new Promise<void>(resolve => later(resolve, delay))
        if (!mounted.current)
          return
        const body = await getSkills()
        if ('error' in body)
          throw new Error(body.error)
        setSkills(body.skills)
      }
    }
    catch (error) { setFormError(error instanceof Error ? error.message : String(error)) }
    finally {
      if (mounted.current)
        setBusy(false)
    }
  }

  const isReposView = sourceFilter === REPOS_FILTER
  const needle = query.trim().toLowerCase()
  const filtered = useMemo(() => orderBy((skills ?? []).filter(skill => (sourceFilter === 'all' || skill.source === sourceFilter) && matchesSkillQuery(skill, needle)), [skill => skill.repository === undefined]), [needle, skills, sourceFilter])
  const filteredRoots = useMemo(() => (roots ?? []).filter(root => matchesRootQuery(root, needle)), [needle, roots])
  const sources = skills === null ? [] : uniq(skills.map(skill => skill.source))
  const skillCountByRepoId = useMemo(() => {
    const counts = new Map<string, number>()
    for (const skill of skills ?? []) {
      const repoId = skill.repository?.id
      if (repoId !== undefined)
        counts.set(repoId, (counts.get(repoId) ?? 0) + 1)
    }
    return counts
  }, [skills])
  const selectableSkillKeys = useMemo(() => filtered.filter(skill => skill.removable).map(skillKey), [filtered])
  const selectableSkillKeySet = useMemo(() => new Set(selectableSkillKeys), [selectableSkillKeys])
  const selectableRootIds = useMemo(() => filteredRoots.map(root => root.id), [filteredRoots])
  const selectableRootIdSet = useMemo(() => new Set(selectableRootIds), [selectableRootIds])
  const visibleSelectedSkillKeys = useMemo(() => selectedSkillKeys.filter(key => selectableSkillKeySet.has(key)), [selectableSkillKeySet, selectedSkillKeys])
  const visibleSelectedRootIds = useMemo(() => selectedRootIds.filter(id => selectableRootIdSet.has(id)), [selectableRootIdSet, selectedRootIds])
  const visibleSelectedSkillKeySet = useMemo(() => new Set(visibleSelectedSkillKeys), [visibleSelectedSkillKeys])
  const visibleSelectedRootIdSet = useMemo(() => new Set(visibleSelectedRootIds), [visibleSelectedRootIds])
  const selectableCount = isReposView ? selectableRootIds.length : selectableSkillKeys.length
  const selectedCount = isReposView ? visibleSelectedRootIds.length : visibleSelectedSkillKeys.length
  const allSelected = selectableCount > 0 && selectedCount === selectableCount
  const visibleCount = isReposView ? filteredRoots.length : filtered.length
  const filterChips = [
    { id: 'all', label: t('filterAll') },
    ...(sources.length > 1 ? sources.map(source => ({ id: source, label: t(SOURCE_LOCALE_KEYS[source] ?? 'sourceCustom') })) : []),
    { id: REPOS_FILTER, label: t('filterRepositories') },
  ]
  const readOnly = editor?.mode === 'view'

  const selectFilter = (next: string): void => {
    setSourceFilter(next)
    if ((next === REPOS_FILTER) !== isReposView) {
      setSelectionMode(false)
      setSelectedSkillKeys([])
      setSelectedRootIds([])
    }
  }

  const exitSelection = (): void => {
    setSelectionMode(false)
    setSelectedSkillKeys([])
    setSelectedRootIds([])
  }

  const toggleSkillSelection = (key: string): void => {
    setSelectedSkillKeys(keys => keys.includes(key) ? keys.filter(item => item !== key) : [...keys, key])
  }

  const toggleRootSelection = (id: string): void => {
    setSelectedRootIds(ids => ids.includes(id) ? ids.filter(item => item !== id) : [...ids, id])
  }

  const toggleSelectAll = (): void => {
    if (isReposView) {
      setSelectedRootIds(allSelected ? [] : selectableRootIds)
      return
    }
    setSelectedSkillKeys(allSelected ? [] : selectableSkillKeys)
  }

  const requestBatchDelete = (): void => {
    if (isReposView) {
      const items = filteredRoots.filter(root => visibleSelectedRootIdSet.has(root.id))
      if (items.length > 0)
        setConfirm({ kind: 'roots', items })
      return
    }
    const names = filtered.filter(skill => skill.removable && visibleSelectedSkillKeySet.has(skillKey(skill))).map(skill => skill.name)
    if (names.length > 0)
      setConfirm({ kind: 'skills', names })
  }

  const confirmTitle = confirm === null
    ? ''
    : confirm.kind === 'skills'
      ? confirm.names.length > 1 ? t('confirmDeleteSkills') : t('confirmDelete')
      : confirm.items.length > 1 ? t('confirmDeleteRepositories') : t('confirmDeleteRepository')

  const confirmDescription = confirm === null
    ? undefined
    : confirm.kind === 'skills'
      ? confirm.names.length > 1 ? t('deleteSkillsSummary', { count: confirm.names.length }) : confirm.names[0]
      : confirm.items.length > 1 ? t('deleteRepositoriesSummary', { count: confirm.items.length }) : confirm.items[0]?.label

  const confirmBody = confirm === null
    ? ''
    : confirm.kind === 'skills'
      ? confirm.names.length > 1 ? t('deleteSkillsWarn') : t('deleteWarn')
      : confirm.items.length > 1 ? t('deleteRepositoriesWarn') : t('deleteRepositoryWarn')

  return (
    <div className="flex flex-col gap-[12px] text-primary">
      <div className="flex flex-wrap items-center gap-[8px]">
        <h2 className="m-0 mr-auto text-[14px] leading-[20px] font-medium text-secondary">{t('skillsTitle')}</h2>
        <div className="grid grid-cols-2 gap-[8px]">
          <Button
            variant="outline"
            className={headerButton}
            disabled={busy}
            onClick={() => {
              setFormError(null)
              setImportOpen(true)
            }}
          >
            {t('importRepository')}
          </Button>
          <Button variant="primary" className={headerButton} icon={<Icon as={Plus} size={13} />} disabled={busy} onClick={() => void doCreate()}>{t('newSkill')}</Button>
        </div>
      </div>
      <div className="flex flex-wrap items-center gap-[8px]">
        {isReposView
          ? roots !== null && (
            <span className="text-[12px] leading-[18px] text-tertiary tabular-nums" role="status">
              {filteredRoots.length}
              /
              {roots.length}
            </span>
          )
          : skills !== null && (
            <span className="text-[12px] leading-[18px] text-tertiary tabular-nums" role="status">
              {filtered.length}
              /
              {skills.length}
            </span>
          )}
        <span className="flex-1" />
        <Input
          className="w-[200px] max-[680px]:w-[140px]"
          type="search"
          placeholder={isReposView ? t('searchRepositories') : t('searchSkills')}
          aria-label={isReposView ? t('searchRepositories') : t('searchSkills')}
          value={query}
          onChange={event => setQuery(event.target.value)}
        />
        <Action variant="toolbar" icon={<Icon as={ArrowRotateRight} />} aria-label={t('refresh')} title={t('refresh')} disabled={busy} onClick={() => void doRefresh()} />
        <Action variant="toolbar" icon={<Icon as={FolderOpen} />} aria-label={t('openUserSkills')} title={t('openUserSkills')} onClick={() => void doOpen({ target: 'user-skills' })} />
      </div>
      <div className="flex items-center gap-[8px] flex-wrap">
        <div className="flex items-center gap-[6px] flex-wrap" role="group" aria-label={t('source')}>
          {filterChips.map(chip => <Pill key={chip.id} active={sourceFilter === chip.id} onClick={() => selectFilter(chip.id)}>{chip.label}</Pill>)}
        </div>
        <div className="ml-auto flex items-center gap-[8px] flex-wrap">
          {selectionMode
            ? (
                <>
                  <span className="text-[12px] leading-[18px] text-secondary tabular-nums" aria-live="polite">
                    {t('selectedCount', { count: selectedCount })}
                  </span>
                  <Button variant="link" className="text-[12px] leading-[18px]" disabled={busy || selectableCount === 0} onClick={toggleSelectAll}>
                    {allSelected ? t('deselectAll') : t('selectAll')}
                  </Button>
                  <Button variant="danger" size="sm" disabled={busy || selectedCount === 0} onClick={requestBatchDelete}>
                    {t('delete')}
                  </Button>
                  <Button variant="link" className="text-[12px] leading-[18px] text-secondary" disabled={busy} onClick={exitSelection}>
                    {t('cancel')}
                  </Button>
                </>
              )
            : (
                <Button variant="link" className="text-[12px] leading-[18px]" disabled={busy || visibleCount === 0} onClick={() => setSelectionMode(true)}>
                  {t('select')}
                </Button>
              )}
        </div>
      </div>

      {isReposView
        ? (
            <>
              {roots === null && <Text size="sm" tone="tertiary">{t('loading')}</Text>}
              {roots !== null && filteredRoots.length === 0 && <Text size="sm" tone="tertiary">{roots.length === 0 ? t('emptyRepositories') : t('noMatchRepositories')}</Text>}
              {filteredRoots.length > 0 && (
                <Card.List className={gridListClass}>
                  {filteredRoots.map((root) => {
                    const selected = selectionMode && visibleSelectedRootIdSet.has(root.id)
                    const subtitle = root.description?.trim() || root.url || root.path || root.roots[0] || root.label
                    const skillCount = skillCountByRepoId.get(root.id) ?? 0
                    return (
                      <Card
                        key={root.id}
                        variant="link"
                        className={`mx-0 border transition-colors ${selected ? 'border-business bg-hover' : 'border-border-l2'} ${selectionMode ? 'cursor-pointer' : ''}`}
                        onClick={selectionMode
                          ? (event) => {
                              if (!busy && !isInteractiveTarget(event.target))
                                toggleRootSelection(root.id)
                            }
                          : undefined}
                      >
                        <Card.Header className="flex-wrap gap-[10px] p-[10px]">
                          {selectionMode && (
                            <Checkbox
                              checked={selected}
                              disabled={busy}
                              aria-label={root.label}
                              onChange={() => toggleRootSelection(root.id)}
                            />
                          )}
                          <Card.Icon><Icon as={root.kind === 'git' ? LogoGithub : FolderOpen} size={24} /></Card.Icon>
                          <Card.Content className="basis-[140px]">
                            <Card.TitleRow>
                              <Card.Title title={root.label}>{root.label}</Card.Title>
                              {root.kind === 'local' && <Tag tone="neutral">{t('repositoryLocal')}</Tag>}
                              {skillCount > 0 && <Tag tone="info">{t('repositorySkillCount', { count: skillCount })}</Tag>}
                              {!root.live && <Tag tone="warning">{t('repositoryMissing')}</Tag>}
                            </Card.TitleRow>
                            <Card.Description title={subtitle}>{subtitle}</Card.Description>
                          </Card.Content>
                          <Card.End className="ml-auto max-w-full flex-wrap justify-end gap-[6px]">
                            <Action
                              variant="toolbar"
                              icon={<Icon as={TrashBin} />}
                              aria-label={t('delete')}
                              title={t('delete')}
                              disabled={busy}
                              className="hover:not-disabled:text-error"
                              onClick={() => setConfirm({ kind: 'roots', items: [root] })}
                            />
                            {root.live && <Action variant="toolbar" icon={<Icon as={FolderOpen} />} aria-label={t('openFolder')} title={t('openFolder')} onClick={() => void doOpen({ target: 'root', id: root.id })} />}
                            {root.kind === 'git' && root.url !== undefined && <Action variant="toolbar" icon={<Icon as={LogoGithub} />} aria-label={t('githubRepository')} title={t('githubRepository')} onClick={() => window.open(root.url, '_blank', 'noopener,noreferrer')} />}
                          </Card.End>
                        </Card.Header>
                      </Card>
                    )
                  })}
                </Card.List>
              )}
            </>
          )
        : (
            <>
              {skills === null && <Text size="sm" tone="tertiary">{t('loading')}</Text>}
              {skills !== null && filtered.length === 0 && <Text size="sm" tone="tertiary">{skills.length === 0 ? t('emptySkills') : t('noMatch')}</Text>}
              {filtered.length > 0 && (
                <Card.List className={gridListClass}>
                  {filtered.map((skill) => {
                    const key = skillKey(skill)
                    const tag = policyTag(skill)
                    const githubUrl = skill.repository?.githubUrl
                    const selected = selectionMode && visibleSelectedSkillKeySet.has(key)
                    return (
                      <Card
                        key={key}
                        variant="link"
                        className={`mx-0 border transition-colors ${selected ? 'border-business bg-hover' : 'border-border-l2'} ${selectionMode && skill.removable ? 'cursor-pointer' : ''}`}
                        onClick={selectionMode && skill.removable
                          ? (event) => {
                              if (!busy && !isInteractiveTarget(event.target))
                                toggleSkillSelection(key)
                            }
                          : undefined}
                      >
                        <Card.Header className="flex-wrap gap-[10px] p-[10px]">
                          {selectionMode && (
                            <Checkbox
                              checked={selected}
                              disabled={busy || !skill.removable}
                              aria-label={skill.name}
                              title={skill.removable ? undefined : t('skillNotRemovable')}
                              onChange={() => toggleSkillSelection(key)}
                            />
                          )}
                          <Card.Icon><Icon as={GraduationCap} size={24} /></Card.Icon>
                          <Card.Content className="basis-[140px]">
                            <Card.TitleRow>
                              <Card.Title title={skill.name}>{skill.name}</Card.Title>
                              {skill.source === 'bundled' && <Tag tone="info">{t(SOURCE_LOCALE_KEYS[skill.source])}</Tag>}
                              {tag.key && <Tag tone={tag.off ? 'warning' : 'neutral'}>{t(tag.key)}</Tag>}
                            </Card.TitleRow>
                            <Card.Description title={skill.description}>{skill.description}</Card.Description>
                          </Card.Content>
                          <Card.End className="ml-auto max-w-full flex-wrap justify-end gap-[6px]">
                            <Action
                              variant="toolbar"
                              icon={<Icon as={TrashBin} />}
                              aria-label={t('delete')}
                              title={skill.removable ? t('delete') : t('skillNotRemovable')}
                              disabled={busy || !skill.removable}
                              className={skill.removable ? 'hover:not-disabled:text-error' : undefined}
                              onClick={() => setConfirm({ kind: 'skills', names: [skill.name] })}
                            />
                            {skill.dir && <Action variant="toolbar" icon={<Icon as={FolderOpen} />} aria-label={t('openFolder')} title={t('openFolder')} onClick={() => void doOpen({ target: 'skill', name: skill.name })} />}
                            {githubUrl !== undefined && <Action variant="toolbar" icon={<Icon as={LogoGithub} />} aria-label={t('githubRepository')} title={t('githubRepository')} onClick={() => window.open(githubUrl, '_blank', 'noopener,noreferrer')} />}
                            <Button variant="outline" size="sm" disabled={busy} onClick={() => void openExisting(skill)}>{skill.editable ? t('edit') : t('view')}</Button>
                            {skill.policyEditable && <Switch checked={skill.invocation.modelInvocable || skill.invocation.userInvocable} onChange={() => void doToggle(skill)} label={t('toggleSkill')} title={t('toggleSkillHint')} disabled={busy} />}
                          </Card.End>
                        </Card.Header>
                      </Card>
                    )
                  })}
                </Card.List>
              )}
            </>
          )}

      <Modal open={editor !== null} onClose={() => setEditor(null)} closeLabel={t('close')} title={editor?.mode === 'edit' ? t('editSkill') : t('viewSkill')} className="w-[min(760px,100%)]!" contentClassName="max-h-[calc(100vh-160px)]! overflow-y-auto">
        {editor && (
          <div className="flex flex-col gap-[10px]">
            <Field label={t('skillName')}>
              <Input value={editor.name} disabled />
            </Field>
            <Field label={t('skillDescription')}>
              <Input value={editor.description} disabled={readOnly} onChange={event => setEditor({ ...editor, description: event.target.value })} />
            </Field>
            <Field label={t('skillWhenToUse')}>
              <Input value={editor.whenToUse} disabled={readOnly} onChange={event => setEditor({ ...editor, whenToUse: event.target.value })} />
            </Field>
            <div className="flex items-center gap-[16px] flex-wrap">
              <Checkbox checked={editor.modelInvocable} disabled={readOnly} onChange={next => setEditor({ ...editor, modelInvocable: next })}>
                {t('modelInvocable')}
              </Checkbox>
              <Checkbox checked={editor.userInvocable} disabled={readOnly} onChange={next => setEditor({ ...editor, userInvocable: next })}>
                {t('userInvocable')}
              </Checkbox>
            </div>
            <div className="flex flex-col gap-[4px] text-[12px] leading-[18px] text-secondary [&>span:first-child]:text-tertiary">
              <div className="flex items-center gap-[6px] flex-wrap">
                <span>{t('skillContent')}</span>
                <span className="flex-1" />
                <SegmentedControl
                  label={t('skillContent')}
                  value={preview ? 'preview' : 'text'}
                  options={[
                    { value: 'preview', label: t('skillPreview') },
                    { value: 'text', label: readOnly ? t('skillPlainText') : t('edit') },
                  ]}
                  onChange={next => setPreview(next === 'preview')}
                />
              </div>
              {preview ? <div className="min-h-[320px] max-h-[60vh] overflow-y-auto border border-border-l2 rounded-[8px] px-[12px] py-[8px] bg-layer-1 text-[13px]"><MarkdownPreview text={editor.content} /></div> : <Textarea value={editor.content} readOnly={readOnly} onChange={event => setEditor({ ...editor, content: event.target.value })} />}
            </div>
            {formError && <Text tone="error">{formError}</Text>}
            <div className="flex items-center gap-[6px] flex-wrap">
              <span className="flex-1" />
              <Button variant="ghost" onClick={() => setEditor(null)}>{readOnly ? t('close') : t('cancel')}</Button>
              {!readOnly && <Button variant="primary" disabled={busy} onClick={() => void doSave()}>{t('save')}</Button>}
            </div>
          </div>
        )}
      </Modal>
      <Modal
        open={confirm !== null}
        onClose={() => setConfirm(null)}
        closeLabel={t('close')}
        title={confirmTitle}
        description={confirmDescription}
        footer={(
          <>
            <Button variant="ghost" disabled={busy} onClick={() => setConfirm(null)}>{t('cancel')}</Button>
            <Button variant="danger" disabled={busy} onClick={() => void doConfirmDelete()}>{t('delete')}</Button>
          </>
        )}
      >
        <p>{confirmBody}</p>
      </Modal>
      <Modal open={importOpen} onClose={() => setImportOpen(false)} closeLabel={t('close')} title={t('importRepositoryTitle')} className="w-[min(680px,100%)]!">
        <div className="flex flex-col gap-[10px]">
          <Text tone="tertiary">{t('importRepositoryHint')}</Text>
          <Field label={t('repository')}>
            <Input
              autoFocus
              placeholder={t('importRepositoryPlaceholder')}
              value={repositoryUrl}
              onChange={event => setRepositoryUrl(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === 'Enter')
                  void doImport()
              }}
            />
          </Field>
          {formError && <Text tone="error">{formError}</Text>}
          <div className="flex items-center gap-[6px] flex-wrap">
            <span className="flex-1" />
            <Button variant="ghost" disabled={busy} onClick={() => setImportOpen(false)}>{t('cancel')}</Button>
            <Button variant="primary" disabled={busy || repositoryUrl.trim() === ''} onClick={() => void doImport()}>{t('importRepository')}</Button>
          </div>
        </div>
      </Modal>
      {toast !== null && <Toast key={toast.seq} text={toast.text} icon={<Icon as={Warning} />} onDone={() => setToast(null)} />}
    </div>
  )
}
