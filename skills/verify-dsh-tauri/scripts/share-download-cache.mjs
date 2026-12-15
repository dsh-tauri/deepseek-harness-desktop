import { execFileSync } from 'node:child_process'
import { lstatSync, mkdirSync, readlinkSync, realpathSync, symlinkSync } from 'node:fs'
import path from 'node:path'
import process from 'node:process'

function mainRoot(cwd) {
  try {
    const common = execFileSync('git', ['rev-parse', '--git-common-dir'], { cwd, encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim()
    const commonDir = path.resolve(cwd, common)
    return path.basename(commonDir) === '.git' ? path.dirname(commonDir) : commonDir
  }
  catch {
    return cwd
  }
}

const cwd = process.cwd()
const sharedRoot = path.join(mainRoot(cwd), '.temp', 'verify-download-cache')
const local = path.join(cwd, 'node_modules', '.cache', 'dsh-e2e')
mkdirSync(sharedRoot, { recursive: true })

let existing = null
try {
  existing = lstatSync(local)
}
catch {}

if (existing !== null) {
  if (!existing.isSymbolicLink()) {
    console.error(`保留现有目录，不覆盖：${local}`)
    console.error(`确认它是可丢弃的缓存后自行移走，再运行本脚本；共享缓存目标为 ${sharedRoot}`)
    process.exit(1)
  }
  let target = ''
  try {
    target = realpathSync.native(local)
  }
  catch {
    console.error(`现有链接已失效，请检查后自行处理：${local} -> ${readlinkSync(local)}`)
    process.exit(1)
  }
  const expected = realpathSync.native(sharedRoot)
  const same = process.platform === 'win32' ? target.toLowerCase() === expected.toLowerCase() : target === expected
  if (!same) {
    console.error(`现有链接指向其他位置：${local} -> ${target}；不覆盖`)
    process.exit(1)
  }
  console.log(`已共用下载缓存：${local} -> ${sharedRoot}`)
}
else {
  mkdirSync(path.dirname(local), { recursive: true })
  symlinkSync(sharedRoot, local, process.platform === 'win32' ? 'junction' : 'dir')
  console.log(`已共用下载缓存：${local} -> ${sharedRoot}`)
}
