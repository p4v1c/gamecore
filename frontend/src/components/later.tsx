/** The large screens that a start does not need. */
import { onDemand } from '../lib/onDemand'

export const SettingsScreen = onDemand(() => import('./modals/SettingsScreen').then(m => m.default))
export const GamepadModal = onDemand(() => import('./modals/GamepadModal').then(m => m.default))
export const GamepadView = onDemand(() => import('./modals/gamepad/DefaultGamepadView').then(m => m.default))
export const CrtStandby = onDemand(() => import('./CrtStandby').then(m => m.default))
