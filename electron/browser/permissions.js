'use strict'
/**
 * What a page may use without being asked.
 *
 * Electron grants every request when nobody answers, the microphone, the
 * camera and opening other programs included. There is no prompt to show on a
 * box driven by a pad, so what is not listed here is refused.
 */
const { isIP } = require('net')
const os = require('os')

const ANY_PAGE = new Set(['fullscreen', 'pointerLock', 'clipboard-sanitized-write',
  'mediaKeySystem', 'storage-access', 'top-level-storage-access'])

function allows(permission, url, mediaTypes, mayListen, mayShare) {
  if (ANY_PAGE.has(permission)) return true
  if (permission === 'display-capture') return mayShare(url)
  // Nothing named was a screen capture before Electron 45: nobody says what it is now.
  if (permission === 'media') return mediaTypes.length > 0 && mediaTypes.every((type) => type === 'audio') && mayListen(url)
  return permission === 'speaker-selection' && mayListen(url)
}

const nobody = () => false

/**
 * @param mayListen (url) => whether that page may use the microphone
 * @param mayShare (url) => whether that page may capture the screen, now
 */
function guard(session, mayListen = nobody, mayShare = nobody) {
  session.setPermissionRequestHandler((_page, permission, answer, details = {}) =>
    answer(allows(permission, details.requestingUrl, details.mediaTypes || [], mayListen,
      (url) => !!details.isMainFrame && mayShare(url))))
  session.setPermissionCheckHandler((_page, permission, origin, details = {}) =>
    allows(permission, origin, [details.mediaType], mayListen, nobody))
}

const LOOPBACK = /^(127\.|0\.0\.0\.0$|::1?$|::ffff:(127\.|0\.0\.0\.0$))/

/** An address of this PC itself, or its name. By its host: the text of
    `http://localhost:x@elsewhere.org/` starts like one of ours. */
function isOwnPage(url) {
  try {
    const { protocol, hostname } = new URL(url)
    const host = hostname.replace(/[[\]]/g, '')
    return protocol === 'http:' && (host === 'localhost' || host === os.hostname().toLowerCase() || (isIP(host) > 0 && LOOPBACK.test(host)))
  } catch { return false }
}

/**
 * This PC's own services (the addons, the backend) ask nothing of a caller from
 * the PC itself, so a page of the internet could overwrite a game or a save.
 * Only their own pages reach them. An address the player goes to stays open.
 */
function keepOffLoopback(session) {
  const refused = async ({ url, method, resourceType, frame, referrer }) => {
    if (resourceType === 'mainFrame' && method === 'GET') return false
    // A service worker has no frame. No page can name another site as its referrer.
    if (isOwnPage(frame ? frame.top?.url : referrer)) return false
    // Resolved: any name can point here.
    const { endpoints } = await session.resolveHost(new URL(url).hostname.replace(/[[\]]/g, ''))
    return endpoints.some(({ address }) => LOOPBACK.test(address))
  }
  // Plain ones only: none of these services speaks TLS on its own port.
  session.webRequest.onBeforeRequest({ urls: ['http://*/*', 'ws://*/*'] }, (request, answer) => {
    // A name nobody knows, a frame gone meanwhile: the request fails by itself.
    refused(request).then((cancel) => answer({ cancel }), () => answer({}))
  })
}

module.exports = { guard, keepOffLoopback }
