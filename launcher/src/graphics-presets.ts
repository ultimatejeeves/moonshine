import { advancedEngineFields, graphicsTabFields, postfxFields, upscalingTabFields, worldFields } from './controls'
import { t } from './i18n'
import { flushSettingWrites, saveConfig } from './persistence'
import { formatChoiceLabel, isNvidiaGpu, settingValue, tx } from './render'
import { state } from './state'
import { type LaunchOptions, type Values } from './types'
import { esc } from './ui'
import { views } from './views'

type GraphicsPreset = {
  launch: Partial<LaunchOptions>
  settings: Values
}

type Profile = {
  id: string; label: string; blurb: string; console: string; mode: string; texture: string; draw: string; density: string; blur: string
  /** DLSS 5 presets, NVIDIA only: its options, the generated frames and what the hint calls its model. */
  nr?: { settings: Values; frames: string; model: string }
}

const profiles: Profile[] = (() => {
  // The DLSS 5 options the two presets below share; the same values as the F10 menu's presets of these names.
  const dlss5 = {
    ray_reconstruction: 'on', neural_rendering: 'off', dlss_nr: 'on', dlss_nr_style: 'natural', dlss_nr_skin_structure: '0.5',
    dlss_nr_blend: 'direct', dlss_nr_passes: '1x', dlss_nr_hdr_bridge: 'on', dlss_nr_hdr_fade: '1-2',
  }
  return [
  { id: 'performance', label: 'Performance', blurb: 'Highest frame rate', console: 'series-s', mode: 'performance', texture: '1 level down', draw: '80%', density: '65%', blur: 'off' },
  { id: 'balanced', label: 'Balanced', blurb: 'The everyday choice', console: 'series-s', mode: 'quality', texture: 'full', draw: '100%', density: '100%', blur: 'default' },
  // The step up for 12 to 16 GB cards (RTX 4070 Ti class): the Series X profile's detail without Quality's native-size cost.
  { id: 'high', label: 'High', blurb: 'Series X detail, upscaled', console: 'series-x', mode: 'quality', texture: 'full', draw: '100%', density: '100%', blur: 'default' },
  { id: 'quality', label: 'Quality', blurb: 'Native resolution, more detail', console: 'series-x', mode: 'native', texture: 'full', draw: '125%', density: '100%', blur: 'default' },
  {
    id: 'fidelity', label: 'High fidelity', blurb: 'DLSS 5 on its fast model', console: 'series-x', mode: 'quality', texture: 'full', draw: '125%', density: '100%', blur: 'default',
    nr: {
      frames: '2x', model: 'fast model',
      settings: { ...dlss5, dlss_nr_preset: 'B (fast)', dlss_nr_intensity: '1.0', dlss_nr_local_structure: '0.8', dlss_nr_scale: '0.67' },
    },
  },
  {
    id: 'ultimate', label: 'Ultimate', blurb: 'DLSS 5 at full strength', console: 'series-x', mode: 'quality', texture: 'full', draw: '150%', density: '100%', blur: 'default',
    nr: {
      frames: '4x', model: 'main model, full strength',
      settings: {
        ...dlss5, dlss_nr_preset: 'A (main)', dlss_nr_intensity: '2.0', dlss_nr_local_structure: '1.0', dlss_nr_scale: '0.75',
        upscaler_sharpening: '0.4',
      },
    },
  },
  ]
})()

function presetOverrides(): [string, string][] {
  const pins = state.config.linux?.pins
  if (!pins) return []
  return (['upscaler', 'upscaler_mode', 'frame_generation'] as const)
    .flatMap(key => pins[key] ? [[key, pins[key]]] : [])
}

function upscalingPreset(nvidia: boolean, mode: string): GraphicsPreset {
  const provider = nvidia ? 'dlss' : 'fsr'
  const settings: Values = {
    upscaler: provider, upscaler_mode: mode, frame_generator: provider, frame_generation: '2x',
  }
  // Compute the writable subset once. Matching, preview and apply must agree.
  for (const [key] of presetOverrides()) delete settings[key]
  if (nvidia) settings.reflex = 'on'
  return { launch: nvidia ? { useMfgUnlocker: true } : {}, settings }
}

/** DLSS 5's NVIDIA-signed model loads on RTX 50 cards only: its presets are offered, and suggested, there alone. */
function runsDlss5(): boolean {
  return isNvidiaGpu() && /RTX\s*50\d0/i.test(state.hardware?.gpu ?? '')
}

function graphicsPresets() {
  const nvidia = isNvidiaGpu()
  const dlss5 = runsDlss5()
  return profiles.filter(profile => dlss5 || !profile.nr).map(profile => {
    const { launch, settings } = upscalingPreset(nvidia, profile.mode)
    launch.console = profile.console
    Object.assign(settings, {
      texture_detail: profile.texture, draw_scale: profile.draw, crowd_density: profile.density,
      traffic_density: profile.density, motion_blur: profile.blur, depth_of_field: profile.blur,
    })
    // On an NVIDIA card every preset says whether DLSS 5 runs, so leaving a DLSS 5 preset turns it off.
    if (nvidia) Object.assign(settings, profile.nr?.settings ?? { dlss_nr: 'off' })
    if (profile.nr) {
      if ('frame_generation' in settings) settings.frame_generation = profile.nr.frames
      const description = [
        'Series X', t('DLSS Quality + Ray Reconstruction'), t('DLSS 5 {0}', t(profile.nr.model)),
        t('Frame generation {0}', profile.nr.frames.replace('x', '×')), t('Draw distance {0}', profile.draw),
      ].join(' · ')
      const tags = ['DLSS 5', t('{0} frames', profile.nr.frames.replace('x', '×'))]
      return { id: profile.id, label: profile.label, blurb: profile.blurb, tags, description, launch, settings }
    }
    const mode = profile.mode === 'native' && !nvidia ? t('Native') : formatChoiceLabel(profile.mode)
    const description = [
      profile.console === 'series-s' ? 'Series S' : 'Series X',
      ...(presetOverrides().length
        ? [upscalingPresetLabel(nvidia, profile.mode)]
        : [t('{0} {1} + {0} FG 2×', nvidia ? 'DLSS' : 'FSR', mode), ...(nvidia ? [t('Reflex and MFG-Unlocker on')] : [])]),
      t('Textures {0}', formatChoiceLabel(profile.texture)),
      t('Draw distance {0}', profile.draw), t('Crowds and traffic {0}', profile.density),
      t('Motion blur and depth of field {0}', formatChoiceLabel(profile.blur)),
    ].join(' · ')
    const tags = [`${nvidia ? 'DLSS' : 'FSR'} ${mode}`, t('{0} frames', '2×')]
    return { id: profile.id, label: profile.label, blurb: profile.blurb, tags, description, launch, settings }
  })
}

/** The preset a new player should start from on this PC, or none while the card is unknown. */
function suggestedPreset(): string | null {
  if (state.hardwarePending || !state.hardware) return null
  const gb = (state.hardware.vramBytes ?? 0) / 2 ** 30
  // DLSS 5's full-strength model is heavy: only the largest card starts on it.
  if (runsDlss5()) return gb >= 23 ? 'ultimate' : gb >= 15 ? 'fidelity' : 'balanced'
  if (gb > 0 && gb < 7.5) return 'performance'
  // Frame generation needs a real frame rate to work from, so a 12 to 16 GB card (RTX 4070 Ti class) starts on
  // Balanced with High as its step up; only a 20 GB or larger card starts on the Series X profile.
  return gb >= 19 ? 'high' : 'balanced'
}

/** The presets as cards: on the home screen and as a step of the first-run setup. */
type PresetRow = { hint: string; control: string; current?: string; suggested?: { id: string; label: string } }

function renderPresetRow(): PresetRow {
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

/** What Play starts, in a line beside the button. */
function launchSummary(): string {
  if (state.hardwarePending || !state.config) return ''
  const preset = graphicsPresets().find(matchesPreset)
  const frames = settingValue('frame_generation')
  const size = state.config.launch.resolution
  return [
    preset ? t(preset.label) : t('Custom mix'),
    ...(/^\d+x\d+$/.test(size ?? '') ? [size.replace('x', '×')] : []),
    ...(isNvidiaGpu() && settingValue('dlss_nr') === 'on' ? ['DLSS 5'] : []),
    ...(/^\dx$/.test(frames) ? [t('{0} frames', frames.replace('x', '×'))] : []),
  ].join(' · ')
}

// Preserve the player's output size, FPS cap and other independent choices.
// Track them alongside the preset so changing any graphics row also clears it.
function graphicsSnapshot(): string {
  return JSON.stringify([...graphicsTabFields, ...postfxFields, ...upscalingTabFields, ...worldFields, ...advancedEngineFields]
    .map(key => key in state.config.launch ? state.config.launch[key as keyof LaunchOptions] : settingValue(key)))
}

const snapshotKey = 'vodka.graphicsPreset'
let snapshot: string | null = null
function matchesPreset({ launch, settings }: GraphicsPreset): boolean {
  if (state.hardwarePending) return false
  if (!snapshot) {
    try { snapshot = localStorage.getItem(snapshotKey) } catch { /* session only */ }
  }
  return (!snapshot || snapshot === graphicsSnapshot()) &&
    Object.entries(launch).every(([key, value]) => state.config.launch[key as keyof LaunchOptions] === value) &&
    Object.entries(settings).every(([key, value]) => settingValue(key) === value)
}

function applyPreset({ launch, settings }: GraphicsPreset, label?: string): void {
  if (Object.keys(launch).length) {
    Object.assign(state.config.launch, launch)
    void saveConfig().catch(() => undefined) // saveConfig reports the error.
  }
  for (const [key, value] of Object.entries(settings)) {
    state.pendingSettingWrites[key] = value
    if (value === 'default') delete state.values[key]
    else state.values[key] = value
  }
  void flushSettingWrites(label)
}

function applyGraphicsPreset(id: string): void {
  const preset = graphicsPresets().find(item => item.id === id)
  if (!preset || state.hardwarePending) return
  applyPreset(preset, presetOverrides().length ? preset.description : t(preset.label))
  snapshot = graphicsSnapshot()
  try { localStorage.setItem(snapshotKey, snapshot) } catch { /* session only */ }
  views.refreshSettingsViewPreservingFocus()
}

function upscalingPresetLabel(nvidia: boolean, mode = 'quality'): string {
  const overrides = presetOverrides()
  if (overrides.length) {
    const { settings } = upscalingPreset(nvidia, mode)
    const applied = ['upscaler', 'upscaler_mode', 'frame_generator', 'frame_generation']
      .filter(key => key in settings)
      .map(key => t('{0}: {1}', t(state.definitions.get(key)?.label ?? key), formatChoiceLabel(settings[key])))
    if (nvidia) applied.push(t('Reflex and MFG-Unlocker on'))
    const excluded = overrides.map(([key, value]) =>
      t('{0}: {1}', t(state.definitions.get(key)?.label ?? key), formatChoiceLabel(value)))
    return [...applied, t('Unchanged by preset · {0}', excluded.join(', '))].join(' · ')
  }
  return nvidia ? t('DLSS Quality + DLSS FG 2× + Reflex + MFG-Unlocker') : t('FSR Quality + FSR FG 2×')
}

// The Settings shortcut changes only upscaling and frame generation.
function applyBestPreset(): void {
  if (state.hardwarePending) return
  const nvidia = isNvidiaGpu()
  applyPreset(upscalingPreset(nvidia, 'quality'), upscalingPresetLabel(nvidia))
  views.refreshSettingsViewPreservingFocus()
}

export { applyBestPreset, applyGraphicsPreset, applyPreset, graphicsPresets, launchSummary, matchesPreset, renderPresetRow, runsDlss5, suggestedPreset, presetOverrides, upscalingPresetLabel }
