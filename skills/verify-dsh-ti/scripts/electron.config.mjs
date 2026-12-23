export default {
  cacheDir: '.temp/verify-vite',
  envFile: false,
  test: {
    include: ['skills/verify-dsh-ti/scripts/electron.e2e.ts'],
    environment: 'node',
    fileParallelism: false,
    testTimeout: 1_800_000,
  },
}
