// What the shell gives the interface, as far as a picture needs it.
const heard = {}
const on = (name) => (act) => { heard[name] = act; return () => { delete heard[name] } }

window.__tell = (name, data) => heard[name]?.(data)
window.gamecore = {
  bootBackground: null,
  bootReady() {}, reboot() {}, shutdown() {}, quit() {}, sessionScreen() {}, setUiScale() {},
  batteryToast() {}, controllerToast() {}, storageToast() {}, coverShow() {}, coverHide() {}, coverFill() {},
  onCoverGame: on('coverGame'), onCoverLeave: on('coverLeave'), onCoverReset: on('coverReset'),
  overlayStart() {}, overlayStop() {}, onOverlayShow: on('overlayShow'), onOverlayWaiting: on('overlayWaiting'), onOverlayHide: on('overlayHide'),
}
