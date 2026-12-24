// What changes from one run to the next is replaced by a mark, so that two runs give the same recording.
// `backend/tests/contract/marks.rs` applies the same rules to the answers of the Rust server.

const TWO_DAYS = 2 * 24 * 3600 * 1000
const ISO_DATE = /\d{4}-\d\d-\d\d[T ]\d\d:\d\d:\d\d(?:[.,]\d+)?(?:Z|[+-]\d\d:\d\d)?/g
const PASSWORD_HASH = /\$argon2id\$[\w+/=,.$-]+/g
const HTTP_DATE = /[A-Z][a-z]{2}, \d\d [A-Z][a-z]{2} \d{4} \d\d:\d\d:\d\d GMT/g
/** The date of a picture, in its address: that of the checkout for a picture of a pack. */
const PICTURE_DATE = /\?v=\d+/g
const SECONDS = /\b\d{10}\b/g
/** Fields whose value is random or given by the system, whatever it is. */
const RANDOM_KEYS = new Set(['pgid', 'pid', 'job', 'boot_id', 'leader_start', 'since_start_s', 'elapsed', 'bg_total'])

const isNow = (time) => Math.abs(time - Date.now()) < TWO_DAYS

/**
 * @param {Array<[string, string]>} places real text and its mark, for example ['/tmp/x/data', '<DATA>']
 * @returns {(value: unknown) => unknown} a function that marks any JSON value
 */
export function marker(places) {
  // Longest first: the data folder is inside the work folder.
  const known = places.filter(([real]) => real)
    .flatMap(([real, mark]) => [[real, mark], [real.replaceAll('\\', '/'), mark], [real.replaceAll('\\', '\\\\'), mark]])
    .sort(([a], [b]) => b.length - a.length)

  function markText(text) {
    let out = text
    for (const [real, mark] of known) out = out.replaceAll(real, mark)
    // A path is written with `/` whatever the system, and only where a mark says it is a path.
    out = out.replace(/<(?:DATA|CODE|HOME|WORK|GAME|CONTRACT)>[^"'\n]*/g, (path) => path.replaceAll('\\\\', '/').replaceAll('\\', '/'))
    out = out.replace(PICTURE_DATE, '?v=<TIME>')
    out = out.replace(SECONDS, (seconds) => (isNow(seconds * 1000) ? '<TIME>' : seconds))
    out = out.replace(PASSWORD_HASH, '<HASH>')
    out = out.replace(ISO_DATE, (date) => (isNow(Date.parse(date.replace(',', '.'))) ? '<DATE>' : date))
    return out.replace(HTTP_DATE, (date) => (isNow(Date.parse(date)) ? '<DATE>' : date))
  }

  return function mark(value, key = '') {
    if (value !== null && RANDOM_KEYS.has(key)) return '<RANDOM>'
    if (typeof value === 'string') return markText(value)
    if (typeof value === 'number') return isNow(value * 1000) ? '<TIME>' : value
    if (Array.isArray(value)) return value.map((item) => mark(item))
    if (value && typeof value === 'object') {
      return Object.fromEntries(Object.entries(value).map(([name, item]) => [markText(name), mark(item, name)]))
    }
    return value
  }
}
