// After `npm install`: the libraries of the interface and of the shell, each at the versions of its own lock.
import { spawnSync } from 'node:child_process'
import { existsSync } from 'node:fs'

for (const folder of ['frontend', 'electron']) {
  if (!existsSync(`${folder}/package-lock.json`)) continue
  // `npm` is a `.cmd` on Windows, which only a shell starts.
  const { status } = spawnSync('npm ci --no-audit --no-fund', { cwd: folder, stdio: 'inherit', shell: true })
  if (status !== 0) process.exit(status ?? 1)
}
