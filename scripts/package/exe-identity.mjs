// Gives Electron's Windows program our name and icon: the taskbar, Alt-Tab and the task manager show them.
//
// The resources are changed where they are, and nothing in the file moves: no tool to trust or to download.

const ICON = 3
const ICON_GROUP = 14
const VERSION = 16
/** A bit of the resource tree: this entry is a folder. */
const FOLDER = 0x80000000

/** Every resource: its type, its id, where its bytes are, and where its length is written. */
function resources(exe) {
  const header = exe.readUInt32LE(0x3c)
  if (exe.toString('latin1', header, header + 4) !== 'PE\0\0') throw new Error('not a Windows program')
  const sections = header + 24 + exe.readUInt16LE(header + 20)
  const count = exe.readUInt16LE(header + 6)
  const section = Array.from({ length: count }, (_, at) => sections + at * 40)
    .find((at) => exe.toString('latin1', at, at + 6) === '.rsrc\0')
  if (section === undefined) throw new Error('this program has no resources')
  const [address, base] = [exe.readUInt32LE(section + 12), exe.readUInt32LE(section + 20)]

  const found = []
  // Type, then id, then language: three levels, never more.
  const walk = (folder, path) => {
    const entries = exe.readUInt16LE(base + folder + 12) + exe.readUInt16LE(base + folder + 14)
    for (let at = base + folder + 16; at < base + folder + 16 + entries * 8; at += 8) {
      const [id, target] = [exe.readUInt32LE(at), exe.readUInt32LE(at + 4)]
      if (target >= FOLDER) {
        if (path.length < 2) walk(target - FOLDER, [...path, id])
      } else {
        const lengthAt = base + target + 4
        found.push({ type: path[0], id: path[1], start: exe.readUInt32LE(base + target) - address + base, length: exe.readUInt32LE(lengthAt), lengthAt })
      }
    }
  }
  walk(0, [])
  return found
}

/** The pictures of an `.ico`, the smallest file first. */
function pictures(ico) {
  return Array.from({ length: ico.readUInt16LE(4) }, (_, at) => {
    const entry = 6 + at * 16
    const [length, start] = [ico.readUInt32LE(entry + 8), ico.readUInt32LE(entry + 12)]
    return { width: ico[entry] || 256, head: ico.subarray(entry, entry + 8), bytes: ico.subarray(start, start + length) }
  }).sort((a, b) => a.bytes.length - b.bytes.length)
}

/** Fills the four places of Electron's icon, from the largest, each with the largest picture that fits. */
function replaceIcon(exe, all, ico) {
  const group = all.find(({ type }) => type === ICON_GROUP)
  if (!group) throw new Error('this program has no icon')
  const ids = Array.from({ length: exe.readUInt16LE(group.start + 4) }, (_, at) => exe.readUInt16LE(group.start + 6 + at * 14 + 12))
  const places = all.filter(({ type, id }) => type === ICON && ids.includes(id)).sort((a, b) => b.length - a.length)
  const left = pictures(ico)
  const used = []
  for (const place of places) {
    while (left.length && left.at(-1).bytes.length > place.length) left.pop()
    const picture = left.pop()
    if (picture) used.push({ place, picture })
  }
  if (!used.length) throw new Error('no picture of the icon fits')
  used.sort((a, b) => a.picture.width - b.picture.width).forEach(({ place, picture }, at) => {
    picture.bytes.copy(exe, place.start)
    exe.writeUInt32LE(picture.bytes.length, place.lengthAt)
    const entry = group.start + 6 + at * 14
    picture.head.copy(exe, entry)
    exe.writeUInt32LE(picture.bytes.length, entry + 8)
    exe.writeUInt16LE(place.id, entry + 12)
  })
  exe.writeUInt16LE(used.length, group.start + 4)
  exe.writeUInt32LE(6 + used.length * 14, group.lengthAt)
}

/** `GameCore` is as long as `Electron`: the lengths written around the words stay true. */
function replaceName(exe, all) {
  const version = all.find(({ type }) => type === VERSION)
  if (!version) throw new Error('this program has no version')
  const block = exe.subarray(version.start, version.start + version.length)
  let count = 0
  for (const word of ['Electron', 'electron']) {
    const [before, after] = [Buffer.from(word, 'utf16le'), Buffer.from('GameCore', 'utf16le')]
    for (let at = block.indexOf(before); at >= 0; at = block.indexOf(before, at + 1), count++) after.copy(block, at)
  }
  if (!count) throw new Error('the name of this program is not Electron')
}

/** Changes `exe` in place. */
export function becomeGameCore(exe, ico) {
  const all = resources(exe)
  replaceIcon(exe, all, ico)
  replaceName(exe, all)
}
