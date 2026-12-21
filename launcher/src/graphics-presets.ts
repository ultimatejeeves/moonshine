import { t } from './i18n'
import { flushSettingWrites, forkDefaultProfile, saveConfig } from './persistence'
import { dlssFgStackState, isNvidiaGpu, settingValue, tx } from './render'
import { state } from './state'
import type { LaunchOptions, Values } from './types'
import { esc } from './ui'
import { views } from './views'

export type GraphicsPreset = {
  launch: Partial<LaunchOptions>
  settings: Values
}

// Moonshine: `blurb` is the short line on the home screen's preset cards.
const profiles = [
  { id: 'max-fps', label: 'Max FPS', mode: 'performance', draw: '50%', density: '40%',
    hint: 'Highest FPS for 8 GB GPUs. Softer image.', blurb: 'Highest frame rate' },
  { id: 'performance', label: 'Performance', mode: 'balanced', draw: '70%', density: '50%',
    hint: 'Smooth FPS with clean visuals.', blurb: 'Smooth and clean' },
  { id: 'balanced', label: 'Balanced', mode: 'quality', draw: '80%', density: '75%',
    hint: 'Best mix of sharpness and FPS.', blurb: 'The everyday choice' },
  { id: 'quality', label: 'Quality', mode: 'quality', draw: '100%', density: '100%',
    hint: 'Full draw distance, crowds, and sharp upscaling.', blurb: 'Full draw distance and crowds' },
]

// Moonshine's own DLSS 5 (`dlss_nr`) presets, RTX 50 only: Quality upscaling with Ray Reconstruction and
// DLSS 5 on top. The same values as the F10 menu's presets of these names.
const dlss5Base: Values = {
  ray_reconstruction: 'on', neural_rendering: 'off', dlss_nr: 'on', dlss_nr_style: 'natural', dlss_nr_skin_structure: '0.5',
  dlss_nr_blend: 'direct', dlss_nr_passes: '1x', dlss_nr_hdr_bridge: 'on', dlss_nr_hdr_fade: '1-2',
}
const dlss5Profiles = [
  { id: 'fidelity', label: 'High fidelity', mode: 'quality', draw: '125%', density: '100%', frames: '2x', model: 'fast model',
    hint: 'DLSS 5 on its fast model', blurb: 'DLSS 5 on its fast model',
    nr: { ...dlss5Base, dlss_nr_preset: 'B (fast)', dlss_nr_intensity: '1.0', dlss_nr_local_structure: '0.8', dlss_nr_scale: '0.67' } },
  { id: 'ultimate', label: 'Ultimate', mode: 'quality', draw: '150%', density: '100%', frames: '4x', model: 'main model, full strength',
    hint: 'DLSS 5 at full strength', blurb: 'DLSS 5 at full strength',
    nr: {
      ...dlss5Base, dlss_nr_preset: 'A (main)', dlss_nr_intensity: '2.0', dlss_nr_local_structure: '1.0', dlss_nr_scale: '0.75',
      upscaler_sharpening: '0.4',
    } },
]

/** DLSS 5's NVIDIA-signed model loads on RTX 50 cards only: its presets are offered, and suggested, there alone. */
export function runsDlss5(): boolean {
  return isNvidiaGpu() && /RTX\s*50\d0/i.test(state.hardware?.gpu ?? '')
}

// Adapted from recompdev/tequila v0.3.0 (49973e7, GPL-3.0) and LMB v0.6.3.
// Only the console selector owns these detail overrides.
const proDetail: Values = {
  bvh_quality: 'ultra',
  rt_directional_shadows: 'low',
  rt_lod_light_shadows: 'on',
  rt_dynamic_shadows: 'on',
  global_illumination_quality: 'high',
  reflection_quality: 'high',
  mirror_quality: 'high',
  directional_shadow_quality: 'high',
  local_shadow_quality: 'high',
  shadow_soft_shadows: 'high',
  directional_screen_space_shadow_quality: '2',
  lighting_quality: 'high',
  particle_quality: 'high',
  subsurface_scatter_quality: 'high',
  tessellation: 'high',
  texture_quality: 'high',
  volumetrics_quality: 'medium',
  water_quality: 'high',
  async_compute_enabled: 'on',
  damage_models_enabled: 'on',
  decal_quality: 'high',
  decoration_resolution_shift: '0',
  deepsurface_quality: 'high',
  fur_display_quality: 'high',
  hair_gpu_memory_budget: 'high',
  hair_simulation_quality: 'high',
  texture_streaming_quality: 'medium',
  ped_max_texture_quality: 'high',
  ped_prop_max_texture_quality: 'high',
  pom_quality: 'high',
  shadow_alpha_shadow_quality: 'high',
  shadow_alpha_tinted_shadows: 'on',
  shadow_grass_shadows: 'high',
  shadow_long_shadows: 'on',
  shadow_particle_shadows: 'on',
  tree_tessellation_enabled: 'off',
  vehicle_max_texture_quality: 'ultra',
  vehicle_hd_count: '2',
  volumetrics_lighting_quality: 'medium',
  volumetrics_raymarch_resolution_unclamped: 'on',
  water_lighting_quality: 'high',
  water_simulation_quality: 'high',
  water_surface_wave_sim_quality: 'high',
  weapon_max_texture_quality: 'medium',
  map_msaa: 'on',
  vrs_enabled: 'on',
  timecycle_quality: 'medium',
}

export function activeConsoleProfile() {
  if (state.config.launch.console !== 'series-x') return 'series-s'
  // Pro is stored as Series X plus overrides, with no separate profile ID.
  // A majority distinguishes a customized Pro from isolated Series X tweaks.
  const entries = Object.entries(proDetail)
  const matches = entries.filter(([key, value]) => settingValue(key) === value)
  return matches.length > entries.length / 2 ? 'ps5-pro' : 'series-x'
}

export function consoleProfileEdit(id: string): GraphicsPreset {
  const pro = id === 'ps5-pro'
  if (!pro && activeConsoleProfile() !== 'ps5-pro') {
    return { launch: { console: id }, settings: {} }
  }
  const nvidia = isNvidiaGpu()
  const dlss = nvidia && ['default', 'dlss'].includes(settingValue('upscaler'))
  const settings: Values = {
    ...proDetail,
    ray_reconstruction: nvidia ? 'on' : 'default',
    reflex: nvidia ? 'boost' : 'default',
  }
  if (!pro) {
    for (const [key, value] of Object.entries(settings)) {
      if (settingValue(key) !== value) delete settings[key]
      else settings[key] = key === 'reflex' && dlss ? 'on' : 'default'
    }
  }
  return { launch: { console: pro ? 'series-x' : id }, settings }
}

export function presetOverrides() {
  const pins = state.config.linux?.pins
  return (['upscaler', 'upscaler_mode', 'frame_generation'] as const).filter(key => pins?.[key])
}

export function smartFrameGeneration(enabled = true): GraphicsPreset {
  // Keep the unlocker choice: RTX 20/30 load it at launch to switch DLSS on in F10.
  if (!enabled) return { launch: {}, settings: { frame_generation: 'default' } }
  const multiplier = state.config.linux?.pins.frame_generation ?? '2x'
  const { provider, streamlineReady, mfgReady } = dlssFgStackState(multiplier, 'dlss')
  // Never trade away the player's neural rendering preference in an automatic preset.
  const unlock = provider === 'unlocker' && streamlineReady && mfgReady && settingValue('neural_rendering') !== 'on'
  const dlss = streamlineReady && (provider === 'native' || provider === 'int8' || unlock)
  return {
    launch: { useMfgUnlocker: unlock },
    settings: { frame_generator: dlss ? 'dlss' : 'fsr', frame_generation: '2x' },
  }
}

export function graphicsPresets() {
  const nvidia = isNvidiaGpu()
  const fg = smartFrameGeneration()
  const pins = presetOverrides()
  const dlss5 = runsDlss5()
  const frames = (settings: Values) => /^\dx$/.test(settings.frame_generation ?? '')
    ? [t('{0} frames', settings.frame_generation.replace('x', '×'))] : []
  const tiers = profiles.map(profile => {
    const settings: Values = {
      ...fg.settings,
      upscaler: nvidia ? 'dlss' : 'fsr', upscaler_mode: profile.mode,
      texture_detail: profile.id === 'max-fps' ? '1 level down' : 'full',
      draw_scale: profile.draw, lod_scale: 'default',
      crowd_density: profile.density, traffic_density: profile.density,
    }
    // Where the DLSS 5 presets are offered, every preset says whether DLSS 5 runs,
    // so leaving one of them (or trimming down from it) turns it off.
    if (dlss5) settings.dlss_nr = 'off'
    for (const key of pins) delete settings[key]
    const upscaling = `${nvidia ? 'DLSS' : 'FSR'} ${t(profile.mode[0].toUpperCase() + profile.mode.slice(1))}`
    const description = [upscaling, ...frames(settings), t('Draw distance {0}', profile.draw),
      t('Crowds and traffic {0}', profile.density)].join(' · ')
    return { ...profile, launch: fg.launch, settings, tags: [upscaling, ...frames(settings)], description }
  })
  if (!dlss5) return tiers
  return [...tiers, ...dlss5Profiles.map(({ nr, frames: count, model, ...profile }) => {
    const settings: Values = {
      ...fg.settings,
      upscaler: 'dlss', upscaler_mode: profile.mode, texture_detail: 'full',
      draw_scale: profile.draw, lod_scale: 'default', crowd_density: profile.density, traffic_density: profile.density,
      ...nr,
    }
    if ('frame_generation' in settings) settings.frame_generation = count
    for (const key of pins) delete settings[key]
    const description = [t('DLSS Quality + Ray Reconstruction'), t('DLSS 5 {0}', t(model)),
      t('Frame generation {0}', count.replace('x', '×')), t('Draw distance {0}', profile.draw)].join(' · ')
    return { ...profile, launch: fg.launch, settings, tags: ['DLSS 5', ...frames(settings)], description }
  })]
}

/** The preset a new player should start from on this PC, or none while the card is unknown. */
export function suggestedPreset(): string | null {
  if (state.hardwarePending || !state.hardware) return null
  const gb = (state.hardware.vramBytes ?? 0) / 2 ** 30
  // DLSS 5's full-strength model is heavy: only the largest card starts on it.
  if (runsDlss5()) return gb >= 23 ? 'ultimate' : gb >= 15 ? 'fidelity' : 'balanced'
  if (gb > 0 && gb < 7.5) return 'max-fps'
  if (gb > 0 && gb < 9) return 'performance'
  // Frame generation needs a real frame rate to work from: only a 20 GB or larger card starts on Quality.
  return gb >= 19 ? 'quality' : 'balanced'
}

/** The presets as cards: on the home screen and as a step of the first-run setup. */
type PresetCards = { hint: string; control: string; current?: string; suggested?: { id: string; label: string } }

export function renderPresetCards(): PresetCards {
  const presets = graphicsPresets()
  const current = presets.find(matchesPreset)
  const entry = current ?? presets[0]
  const suggested = presets.find(item => item.id === suggestedPreset())
  const cards = presets.map(item => `
    <button type="button" class="preset-card${item === suggested ? ' suggested' : ''}" role="radio" id="graphics-${item.id}" data-action="graphics-preset"
      data-profile="${item.id}" title="${esc(item.description)}" aria-checked="${item === current}"
      tabindex="${item === entry ? 0 : -1}"${state.hardwarePending ? ' disabled' : ''}>
      <span class="preset-name">${tx(item.label)}</span>
      <span class="preset-blurb">${tx(item.blurb)}</span>
      <span class="preset-tags">${item.tags.map(tag => `<span class="preset-tag">${esc(tag)}</span>`).join('')}</span>
    </button>`).join('')
  return {
    hint: state.hardwarePending ? t('Detecting…') : current?.description
      ?? t('Custom mix: your own choices below. Pick a card to go back to a preset.'),
    control: `<div class="preset-cards" role="radiogroup" aria-label="${tx('Preset')}">${cards}</div>`,
    current: current?.id,
    suggested: suggested && { id: suggested.id, label: suggested.label },
  }
}

// Frame generation is independently adjustable and runtime availability can change.
export function matchesPreset({ settings }: GraphicsPreset): boolean {
  return !state.hardwarePending &&
    Object.entries(settings).every(([key, value]) =>
      key === 'frame_generation' || key === 'frame_generator' || settingValue(key) === value)
}

export function needsMoreVram(id: string): boolean {
  const bytes = state.hardware?.vramBytes
  return id === 'ps5-pro' && bytes != null && bytes > 0 && bytes < 11.5 * 2 ** 30
}

export function applyPreset({ launch, settings }: GraphicsPreset, label?: string): void {
  if (Object.keys(launch).length) {
    Object.assign(state.config.launch, launch)
    void saveConfig(Object.keys(settings).length ? undefined : label).catch(() => undefined) // saveConfig reports the error.
  }
  void applyPresetSettings(settings, label)
}

export function applyPresetSettings(settings: Values, label?: string): Promise<void> {
  if (!Object.keys(settings).length) return Promise.resolve()
  for (const [key, value] of Object.entries(settings)) {
    state.pendingSettingWrites[key] = value
    if (value === 'default') delete state.values[key]
    else state.values[key] = value
  }
  return flushSettingWrites(label)
}

let historyEntry: { profile: string; dataDir: string; id?: string; undo?: GraphicsPreset } | undefined

export function clearPresetHistory(): void {
  historyEntry = undefined
}

export function presetHistory(currentId?: string) {
  if (currentId && state.settingsLoaded) {
    const { activeProfile: profile, paths: { dataDir } } = state.config
    if (historyEntry?.profile !== profile || historyEntry?.dataDir !== dataDir) {
      historyEntry = { profile, dataDir, id: currentId }
    } else historyEntry.id = currentId
  }
  if (historyEntry?.profile === state.config.activeProfile && historyEntry?.dataDir === state.config.paths.dataDir) {
    return historyEntry
  }
}

// Capture only keys owned by that action, including missing INI overrides.
export function presetUndo(edit: GraphicsPreset): GraphicsPreset {
  const launch = state.config.launch
  return {
    launch: Object.fromEntries(Object.keys(edit.launch).map(key => [key, launch[key as keyof LaunchOptions]])),
    settings: Object.fromEntries(Object.keys(edit.settings).map(key => [key, settingValue(key, 'saved')])),
  }
}

export function applyWithUndo(edit: GraphicsPreset, label: string, tier?: string): void {
  if (state.hardwarePending || !state.settingsLoaded || state.editingProfile) return
  const undo = presetUndo(edit)
  const id = tier ?? presetHistory()?.id ?? graphicsPresets().find(matchesPreset)?.id
  if (state.config.activeProfile === 'Default') forkDefaultProfile()
  historyEntry = { profile: state.config.activeProfile, dataDir: state.config.paths.dataDir, id, undo }
  applyPreset(edit, label)
  views.refreshSettingsViewPreservingFocus()
}

// The saved values the console row's Pro replaced, given back once when the row leaves Pro.
// Only keys still at their Pro value use them.
let beforePro: { profile: string; dataDir: string; settings: Values } | undefined

export function applyConsoleProfile(id: string): void {
  if (!['series-s', 'series-x', 'ps5-pro'].includes(id)) return
  if (state.hardwarePending || !state.settingsLoaded || state.editingProfile) return
  const edit = consoleProfileEdit(id)
  const entering = id === 'ps5-pro' && activeConsoleProfile() !== 'ps5-pro'
  const replaced = entering ? presetUndo(edit).settings : undefined
  const { activeProfile, paths: { dataDir } } = state.config
  if (id !== 'ps5-pro' && beforePro?.profile === activeProfile && beforePro.dataDir === dataDir) {
    // Only keys still at their Pro value are in the edit; edits made under Pro stay.
    for (const key of Object.keys(edit.settings)) {
      const value = beforePro.settings[key]
      if (value && value !== 'default') edit.settings[key] = value
    }
    // Once: no control returns to Pro after the row leaves it, so later values would be stale.
    beforePro = undefined
  }
  applyWithUndo(edit, t('Console profile'))
  // After the edit, which may have forked the Default profile.
  if (replaced) beforePro = { profile: state.config.activeProfile, dataDir: state.config.paths.dataDir, settings: replaced }
}

export function applyGraphicsPreset(id: string): void {
  const preset = graphicsPresets().find(item => item.id === id)
  if (preset) applyWithUndo(preset, t(preset.label), id)
}

export function undoGraphicsPreset(): void {
  const entry = presetHistory()
  if (!entry?.undo || state.editingProfile) return
  for (const key of presetOverrides()) delete entry.undo.settings[key]
  applyPreset(entry.undo, t('Undo'))
  entry.undo = undefined
  views.refreshSettingsViewPreservingFocus()
}

export function experimentalOverrides(): string[] {
  // A Pro profile can have extra overrides. Keep its curated detail intact.
  const pro = activeConsoleProfile() === 'ps5-pro'
  return [...state.definitions.values()]
    .filter(({ advanced, key }) => advanced && settingValue(key) !== 'default' && !(pro && settingValue(key) === proDetail[key]))
    .map(def => def.key)
}

export function resetExperimental(): void {
  const settings = Object.fromEntries(experimentalOverrides().map(key => [key, 'default']))
  applyPreset({ launch: {}, settings }, t('Reset'))
  views.refreshSettingsViewPreservingFocus()
}
