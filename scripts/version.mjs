// The version lives in several files; this keeps them together.
//
//   node scripts/version.mjs                 prints the version, fails if the files disagree
//   node scripts/version.mjs patch|minor|major|1.2.3   changes it in every file
import { readFileSync, writeFileSync } from 'node:fs'

const files = [
  // [path, pattern with the version in group 2]
  ['Cargo.toml', /^(version = ")([^"]+)(")/m],
  ['Cargo.toml', /^(weighing-scale-engine = \{ version = ")([^"]+)(")/m],
  ['crates/engine/Cargo.toml', /^(version = ")([^"]+)(")/m],
  ['package.json', /^(  "version": ")([^"]+)(")/m],
  ['simulator/package.json', /^(  "version": ")([^"]+)(")/m],
  ['simulator/src-tauri/tauri.conf.json', /^(  "version": ")([^"]+)(")/m],
]

const found = files.map(([path, re]) => {
  const m = readFileSync(path, 'utf8').match(re)
  if (!m) throw new Error(`${path}: no version found`)
  return [path, m[2]]
})
const current = found[0][1]
const odd = found.filter(([, v]) => v !== current)

const arg = process.argv[2]
if (!arg) {
  if (odd.length) {
    console.error(`The version is ${current} in Cargo.toml but:`)
    for (const [p, v] of odd) console.error(`  ${p}: ${v}`)
    console.error('Run: node scripts/version.mjs ' + current)
    process.exit(1)
  }
  console.log(current)
  process.exit(0)
}

let next = arg
const [maj, min, pat] = current.split('-')[0].split('.').map(Number)
if (arg === 'major') next = `${maj + 1}.0.0`
else if (arg === 'minor') next = `${maj}.${min + 1}.0`
else if (arg === 'patch') next = `${maj}.${min}.${pat + 1}`
else if (!/^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/.test(arg)) {
  console.error(`Not a version: ${arg} (use patch, minor, major or X.Y.Z)`)
  process.exit(2)
}

for (const [path, re] of files) {
  const text = readFileSync(path, 'utf8')
  writeFileSync(path, text.replace(re, `$1${next}$3`))
}
console.log(next)
