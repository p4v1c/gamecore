'use strict'
/** What the interface's windows ask and tell the server. */

/** One request on this machine: longer, the server hangs. */
const REQUEST_LIMIT_MS = 1500

/** The longest save (15 s), an emulator that will not leave, and the order itself. */
const LONGEST_MS = 60000

/**
 * Asks for what waits for every game to close: a last save takes longer than one request.
 * @param patience then the server is asked whether it still lives, and is waited for if so
 * @returns whether the server did it. `false`: it refused, or it hangs.
 */
async function serverDoes(backend, route, body, patience) {
  const answer = backend.tell(route, body, LONGEST_MS)
  for (;;) {
    let timer
    const late = new Promise((done) => { timer = setTimeout(done, patience, null) })
    const done = await Promise.race([answer, late])
    clearTimeout(timer)
    if (done !== null) return done
    if (!(await backend.isReady())) return false
  }
}

/** @param address `http://127.0.0.1:<port>`, never a name: looking one up waited for the network */
function createBackend(address) {
  /** Everything a launch needs has started, not only "something listens". */
  async function isReady() {
    try {
      const answer = await fetch(`${address}/api/ready`, { signal: AbortSignal.timeout(REQUEST_LIMIT_MS) })
      return answer.ok && (await answer.json()).ready === true
    } catch { return false }
  }

  /** @returns whether the server did it */
  async function tell(route, body = {}, limit = REQUEST_LIMIT_MS) {
    try {
      const answer = await fetch(address + route, {
        method: 'POST', headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(body), signal: AbortSignal.timeout(limit),
      })
      if (!answer.ok) console.warn(`[shell] ${route}: the server answered ${answer.status}`)
      return answer.ok
    } catch (error) {
      console.warn(`[shell] ${route}: the server did not answer:`, error.message)
      return false
    }
  }

  return {
    isReady,
    tell,
    /** Only the window in front hears the pad, and Windows refuses this one that place while
     *  another program's window has it. The server is let through. */
    askForThePad: () => tell('/api/games/interface'),
  }
}

module.exports = { createBackend, serverDoes }
