# Third-party notices

## deepseek-ai/deepseek-harness

- Repository: <https://github.com/deepseek-ai/deepseek-harness>
- Reference version: `dsh-v0.4.0-rc.1`
- Reference revision: `a27af8b2726eccfcbdbffc1c79b5100248bb81bc`
- Previous documented reference: `dsh-v0.2.2-rc.2` (`ddac96760b6edf8fa0fe17cbdcf0b512f4c12b2c`); before that `dsh-v0.2.1-rc.1` (`1600d8a1e140dcde43a1a0941940a0480712c011`), and alpha.1 (`5badb15009ae1756c3afe0ae0cef1faafc290ccc`) remains historical attribution. This release does not recopy or revalidate every derived file.
- Source: `source/deepseek-harness`
- Support policy: recommended core `0.4.0-rc.1`, minimum core `0.4.0-rc.1` (the package `engines.dsh` range and the compatibility record below are the same floor); earlier cores are unsupported. Verification scope: [current compatibility record](<../builtin-plugin-tauri/docs/compatibility-0.4.0-rc.1.md>). Earlier version comparisons below are historical, not a current support promise.
- License: MIT — Copyright (c) 2026 DeepSeek

Derived (upstream `packages/client/ui-settings-models/` → this package `src/`):

- `src/index.ts` → `host/apply.ts`
- `src/onboarding-config.ts`, `src/onboarding-copy.ts` → `shared/onboarding-config.ts`, `shared/onboarding-copy.ts`
- `src/client/index.ts` → `client/register/models.ts`, `client/index.ts`
- `src/client/ModelsSection.tsx` → `client/models/ModelsSection.tsx`
- `src/client/AuxiliaryModels.tsx` → `client/models/AuxiliaryModels.tsx` (`auxiliaryActions` split into `client/models/auxiliary-actions.ts`)
- `src/client/PluginModels.tsx` → `client/models/PluginModels.tsx`
- `src/client/DeepSeekModelsEditor.tsx` → `client/models/DeepSeekModelsEditor.tsx`
- `src/client/DeepSeekOnboardingDialog.tsx` → `client/models/DeepSeekOnboardingDialog.tsx`
- `src/client/ProviderEditor.tsx` → `client/models/ProviderEditor.tsx`
- `src/client/CustomProviderCard.tsx` → `client/models/CustomProviderCard.tsx`
- `src/client/ModelListEditor.tsx`, `ModelRow.tsx`, `ModelInputTypes.tsx`, `EditorFooter.tsx` → `client/models/` (same names)
- `src/client/OnboardingModal.tsx`, `WelcomeNotice.tsx` → `client/models/` (same names)
- `src/client/apiKey.ts`, `protocol-label.ts`, `operations.ts`, `schema-operations.ts`, `slot-contract.ts`, `store.ts`, `welcome-store.ts`, `locales.ts` → `client/models/` (same names)

补充 0.4 辅助模型设置：

- `cordis.patch.yml` 在启用 `dsh-tauri-model` 时禁用官方 `ui-settings-models`，而本 fork 此前未包含上游 `0.4.0-rc.1` 的辅助模型设置。现补入 `AuxiliaryModels.tsx`、`PluginModels.tsx` 以及 `store.ts` 中对 `auxiliary-model` 命名空间的读取、保存与重载逻辑，恢复“设置 → 模型”的默认辅助模型区和插件页的任务模型覆盖；样式仍按本包 `css-render` 的 `styles.ts` 实现，插槽契约 `slot-contract.ts` 增加 `plugins.item` 与 `plugins.bundle.settings` 的声明。

Synced `0.2.2-rc.2` → `0.2.3-alpha.4`:

- `ModelListEditor.tsx`: the candidate picker filters through `TextSearchIndex` from `@deepseek-ai/dsh-util-text-search` (upstream commit `a5bdc28238`; migration guide `docs/upgrade-guide/v0.2.2-rc.2/shared-search-filter/guide.md`), inlined into the client bundle together with its `fuzzysort` dependency. The temporary local `rankByName` port in `dsh-tauri-ui/client` is gone; the temporary import of that port is gone with it. Empty queries return the source list unchanged, so the picker keeps its original ordering when the field is cleared.
- `store.ts` / `client/index.ts`: model discovery reads `remote.models.catalog()` (was `remote.session.modelCatalog()`), and `remote.models` replaces `remote.session` in the inject list. The nested-service read stays defensive, so an older core yields "no catalog" instead of a crash.
- `store.ts`: `PI_AI_ADAPTER_NS`, `PI_AI_PROFILE_PATH` and `adapterNsOf()` arrive; `ProviderRow.adapterNs` names the adapter namespace a provider form actually edits, and `protocolChoices()` takes the settings path as a parameter instead of the hard-coded `['providers', probe]`.
- `ModelsSection.tsx` / `ProviderEditor.tsx`: `needsSetup` and every `settings.models.provider-card` `entryKey` use `adapterNs`; the editor picks its layout, discovery namespace and protocol choices from `adapterNs` while writes keep the entry's own namespace.
- Client imports: `@deepseek-ai/dsh-client-ui-primitives` and `@deepseek-ai/dsh-client-ui-slots` are imported through their `/client` subpaths, matching upstream now that the root specifier only ships the host stub.
- `ModelInputTypes.tsx`: the image resize field follows the `imageMaxBytes` → `imageTargetBytes` rename (upgrade guide `docs/upgrade-guide/v0.2.2-rc.5/pi-image-resize-defaults/guide.md`).
- `ModelsSection.tsx`: the idle/error early returns moved below the hooks, a missing credential renders the localized `credentialMissing` hint instead of a bare icon, and the expanded card header shows the editor route.
- `FoldSection.tsx` (new, styled by this package's `css-render` `styles.ts`): model-list and DeepSeek-model sections fold from their header; the notice stays outside the fold and the body stays mounted while collapsed, so drafts and in-flight fetches survive a collapse.
- `ApiKeyInput.tsx` (new): a saved key renders read-only with explicit replace / clear actions (`onBlur` settles the draft, Enter returns to read-only, `onMouseDown` keeps Safari from stealing focus); the old backspace-clears-the-key path is gone.
- `useInvalidFocus.ts` (new) and the `ModelRowsCheck` plumbing: a refused save focuses the first invalid field and expands the row/section that holds it; invalid fields carry `aria-invalid` / `aria-describedby` plus the inline message.
- `ModelRow.tsx` / `use-model-row-drag.ts` (new): a collapsed row is its own drag source and the id/name inputs only appear while expanded. This fork keeps its keyboard reorder path (`use-model-row-keys.ts`), which upstream dropped — the two coexist on purpose.
- `model-compat.ts`: Gemini reasoning levels follow upstream's five entries (`xhigh` included), and the initial reasoning level no longer defaults to `off`.
- Not followed, and not claimed as aligned: the upstream `Config` → `Volatile`/`SyncedConfig` host channel and the onboarding `hooks.automatic` snapshot. This fork keeps its own host half (`host/apply.ts` through `webserver/index-inject`), so those stay out until a carrier-level rewrite makes sense.

Synced `0.2.0-rc.1` → `0.2.0-rc.2`:

- `ui-settings-models/` — this package's derived source — carries no code change across the range; only its `package.json` version string moves.
- The release's third-party model-catalog and compatibility refresh (`pi-ai` 0.87.1) needs nothing here: no `pi-ai` compat field is named in this package (`deferredToolsMode`, `supportsToolReferences`, `supportsMidConvo*`, `sessionAffinityFormat`, `mistral-conversations` are all absent), `model-compat.ts` keeps writing `thinkingFormat` / `chatTemplateKwargs` / `supportsDeveloperRole`, and the preset catalog is sourced from the live LiteLLM index instead of `pi-ai`'s bundled model ids.
- `ModelListEditor.tsx`: the fetched-model picker takes the release's model-picker search posture. The search field gains ArrowUp / ArrowDown (wrapping), Home / End, Enter to toggle the active row, and Escape to close, with the active row scrolled into view and highlighted.

Synced `0.1.7-alpha.1` → `0.1.7-rc.2`:

- `store.ts`: the account route (`deepseek-account`) is joined out of the credential space — no `apiKeyEnv`, no credential read, availability from the model catalog remote; hidden while signed out; `providerUsable` answers through `accountAvailable`.
- `store.ts`: account and official routes sort first, in that order.
- `ModelsSection.tsx`: `needsSetup` never renders the account row as a setup card; the account row shows the localized `deepSeekAccount` name; the delete dialog's initial focus moves to `data-modal-autofocus`.
- `ProviderEditor.tsx` / `CustomProviderCard.tsx`: the account route edits only its model catalog (no key field, no credential describe); every key input uses `autoComplete="new-password"`.
- `ModelListEditor.tsx`: candidate ids carry `title={name ?? id}`.
- `register/models.ts` + `client/index.ts`: `remote.models` joins the inject list; `credentials/record-updated` refreshes the page; the internal-testing notice step is no longer registered on the desktop carrier.
- `styles.ts`: the upstream CSS token migration (radius scale, settings-card fill and stroke, focus-ring token, business-state ink) plus the candidate-id ellipsis.

Kept from upstream:

- The slot contracts are unchanged: `settings.section`, `settings.onboarding`, `settings.models.sign-in`, the `llm-deepseek` settings namespace, and the `credentialOnboarding` gate published through the `webserver/index-inject` global. The remote surface moved with upstream to the `remote.models` namespace (see the `0.2.2-rc.2` → `0.2.3-alpha.4` entry above).
- The `'dshDesktop' in globalThis` precondition of the official credential onboarding is preserved, so the local API-key flow never competes with the official account flow.
- The DeepSeek credential-onboarding step stays registered on the desktop carrier (upstream registers it there too); only its automatic posture is gated.

Re-implemented instead of copied:

- Styling runs on this repo's `css-render` stack (`client/models/styles.ts`, `client/models/styles.overrides.ts`); upstream `.module.css` files are not copied.
- `client/register/styles.ts`, `client/models/remote.ts`, `client/models/settings-forms.ts`, `client/types/remotes.ts`, `client/constants/index.ts` are this repo's own glue.

## Historical compatibility `0.2.0-rc.2` → `0.2.1-alpha.1`

- The derived `packages/client/ui-settings-models/src/` tree is byte-for-byte unchanged across this corridor, including onboarding, credential events, provider forms, model compatibility fields, and slots.
- The new Cordis release needs its matching Include, Loader, and Group peers. They are pinned in the workspace so the fork shares the same augmented `Context` as the official client packages.

## License

```text
MIT License

Copyright (c) 2026 DeepSeek

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
