'use strict'
/** What the interface's windows ask and tell the server. */

/** One request on this machine: longer, the server hangs. */
const REQUEST_LIMIT_MS = 1500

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
    /** On the desktop the system's idle timers decide; GameCore takes them back on return. */
    announceDesktop: (active) => tell('/api/standby/desktop', { active }),
    /** Only the window in front hears the pad, and Windows refuses this one that place while
     *  another program's window has it. The server is let through. */
    askForThePad: () => tell('/api/games/interface'),
  }
}

module.exports = { createBackend }
