import { spawn } from 'node:child_process'
import process from 'node:process'

const TRANSIENT_TIMESTAMP_FAILURE = /A timestamp was expected but was not found|The timestamp service is not available|unable to communicate with the timestamp service|The timestamp service returned an invalid response/i

export function isTransientTimestampFailure(output) {
  return TRANSIENT_TIMESTAMP_FAILURE.test(output)
}

export function runSigningCommand({
  command,
  args,
  attempts = 3,
  retryDelayMs = 30_000,
  stdout = process.stdout,
  stderr = process.stderr,
  sleep = delay => new Promise(resolve => setTimeout(resolve, delay)),
}) {
  const runAttempt = attempt => new Promise((resolve) => {
    stdout.write(`[macos-sign] attempt ${attempt}/${attempts}: ${command} ${args.join(' ')}\n`)
    const child = spawn(command, args, { stdio: ['inherit', 'pipe', 'pipe'] })
    let output = ''
    let settled = false
    const finish = (result) => {
      if (settled)
        return
      settled = true
      resolve(result)
    }
    const forward = target => (chunk) => {
      const text = chunk.toString()
      output = `${output}${text}`.slice(-262_144)
      target.write(chunk)
    }
    child.stdout.on('data', forward(stdout))
    child.stderr.on('data', forward(stderr))
    child.on('error', (error) => {
      stderr.write(`[macos-sign] failed to start ${command}: ${error.message}\n`)
      finish({ status: 1 })
    })
    child.on('close', (code) => {
      if (settled)
        return
      const status = code ?? 1
      if (status === 0) {
        stdout.write(`[macos-sign] attempt ${attempt}/${attempts} succeeded\n`)
        finish({ status: 0 })
        return
      }
      stderr.write(`[macos-sign] attempt ${attempt}/${attempts} failed with exit code ${status}\n`)
      const transient = isTransientTimestampFailure(output)
      if (transient && attempt < attempts) {
        stderr.write(`[macos-sign] transient codesign timestamp failure; retrying in ${retryDelayMs}ms\n`)
        const delay = retryDelayMs > 0 ? sleep(retryDelayMs) : Promise.resolve()
        delay.then(() => runAttempt(attempt + 1)).then(finish)
        return
      }
      if (transient)
        stderr.write(`::error::[macos-sign] codesign timestamp failure persisted after ${attempts} attempts (exit code ${status})\n`)
      else
        stderr.write(`::error::[macos-sign] non-transient signing failure (exit code ${status}); not retrying\n`)
      finish({ status })
    })
  })
  return runAttempt(1)
}
