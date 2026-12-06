import antfu from '@antfu/eslint-config'

export default antfu({
  react: true,
  ignores: ['AGENTS.*', 'docs', 'skills', 'node_modules', 'dist', '**/dist.shell/**', 'target', 'apps/desktop/src-tauri', 'packages/*/skills'],
}, {
  files: ['packages/**/*.{ts,tsx,jsx,mts,cts}'],
  rules: { 'react-refresh/only-export-components': 'off' },
})
