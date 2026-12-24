import React from 'react'
import ReactDOM from 'react-dom/client'
import './fonts.css'
import './tokens.css'
import App from './App'
import ErrorBoundary from './components/ErrorBoundary'
import OverlayScreen from './components/OverlayScreen'
import LaunchCover from './components/LaunchCover'
import { api } from './api'
import { installErrorReports } from './lib/reportErrors'

installErrorReports()

// The launch cover (electron/cover.js): a transparent window of its own.
const isCover = window.location.pathname === '/cover'
// The bezel around a game: the same kind of window.
const isOverlay = window.location.pathname === '/overlay'
if (isCover || isOverlay) {
  document.documentElement.classList.add('overlay-mode')
  document.body.classList.add('overlay-mode')
} else {
  // Settings → Display → Scale, put back at every start. Never on the cover
  // or the bezel: they are drawn to the size of the screen.
  api.display.scale().then((r) => window.gamecore?.setUiScale?.(r.scale)).catch(() => {})
}

ReactDOM.createRoot(document.getElementById('root')!).render(
  <React.StrictMode>
    {/* Last net. Anything that escapes a surface boundary lands here rather
       than on a white screen the user cannot recover from without a mouse. */}
    {isCover ? <LaunchCover /> : isOverlay ? <OverlayScreen /> : <ErrorBoundary fallback={
      <div style={{
        width: '100%', height: '100%', display: 'flex', alignItems: 'center',
        justifyContent: 'center', flexDirection: 'column', gap: 10,
        fontFamily: 'var(--gc-font-ui)', color: '#fff', textAlign: 'center', padding: 40,
      }}>
        <div style={{ fontSize: 18, fontWeight: 700 }}>GameCore could not start the interface</div>
        <div style={{ fontSize: 15, color: 'var(--gc-ink-2)' }}>
          Hold L1 + R1 for 2 seconds to force the default theme, then restart.
        </div>
      </div>
    }>
      <App />
    </ErrorBoundary>}
  </React.StrictMode>
)
