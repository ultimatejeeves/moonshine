import { backendText } from '../backend-text'
import { defaultUpscalerMode, icons, outputSize, segmentedTitleControls } from '../controls'
import { updateFrameMetrics } from '../frameMetrics'
import { activeConsoleProfile, presetOverrides, renderPresetCards } from '../graphics-presets'
import { getLanguage, listSeparator, t } from '../i18n'
import {
  compactGpuName,
  displayChoice,
  el,
  formatBytes,
  formatDuration,
  formatChoiceLabel,
  frameGenerationOptions,
  getFieldDimState,
  isNvidiaGpu,
  renderResolutionSelectHtml,
  renderSegmentedHtml,
  renderUpscalerModeSelectHtml,
  replaceContent,
  runtimeNote,
  selectedRuntimes,
  settingValue,
  tx,
} from '../render'
import { playWhenDone, shadersReady } from '../preparation'
import { renderPlayProfiles } from '../profiles'
import { ShaderStats } from '../shaderStats'
import { state } from '../state'
import { type LogLine, type ProcessKind } from '../types'
import { esc, renderSwitch } from '../ui'
import { type Page, views } from '../views'
import { renderFitHint } from '../vram-fit'
import { consoleField, renderConsoleProfileControl } from './settings/presets'
import {
  firstRunPlayHint, firstRunReady, firstRunSubtitle, refreshFirstRun, renderFirstRunSetup, showFirstRun, updateFirstRunActions,
} from './first-run'

function resetLiveMetrics(kind: ProcessKind): void {
  state.telemetry = { startedAt: Date.now(), fps: null, frameMs: null }
  if (kind === 'play') state.shaderResult = undefined
  if (kind === 'shaders') {
    state.shaderStats = new ShaderStats()
    state.shaderResult = undefined
  }
}

function ingestLogMetrics(line: LogLine): void {
  const text = line.text
  if (state.process?.active && state.process.kind === 'play') {
    updateFrameMetrics(state.telemetry, text)
  }
  if (state.process?.active && state.process.kind === 'shaders' && state.shaderStats.ingest(text)) updateShaderDrawer()
}

function updateShaderDrawer(): void {
  const result = el('shader-result')
  const summary = el('shader-result-text')
  if (result && summary) {
    result.hidden = !state.shaderResult || !!state.process?.active || (state.firstRunPending && state.shaderResult.interrupted)
    if (state.shaderResult) summary.textContent = state.shaderStats.summary(state.shaderResult.interrupted, t, getLanguage())
  }
  const drawer = el('shader-drawer')
  const show = !!state.process?.active && state.process.kind === 'shaders'
  if (drawer) drawer.hidden = !show
  const limitEl = el('shader-compile-limit')
  if (limitEl) {
    const limit = show ? state.shaderStats.compileLimit : null
    const notice = !limit ? '' : limit.reason === 'commit'
      ? state.boot?.platform?.requiredChecks.includes('setup')
        ? t('Memory is low. Worker limit reduced to {0}.', limit.workers)
        : t('Windows is near its commit limit. Worker limit reduced to {0}.', limit.workers)
      : t('Available RAM is low. Worker limit reduced to {0}.', limit.workers)
    limitEl.hidden = !notice
    if (limitEl.textContent !== notice) limitEl.textContent = notice
  }
  if (!show || !state.process) return

  const msgEl = el('shader-msg')
  const pctEl = el('shader-pct')
  const track = el('shader-track')
  const fill = el('shader-fill')
  const cTrans = el('shader-c-translated')
  const cCached = el('shader-c-cached')
  const cPipes = el('shader-c-pipelines')
  const cElapsed = el('shader-c-elapsed')

  const label = el('shader-counter-label')
  if (label) label.textContent = t(state.shaderStats.label)
  const done = state.process.done ?? state.shaderStats.done
  const total = state.process.total ?? state.shaderStats.total
  const hasDeterminate = done != null && total != null && total > 0
  const pct = hasDeterminate ? Math.min(100, Math.round((Math.min(done, total) / total) * 100)) : null

  if (msgEl) {
    if (hasDeterminate) {
      msgEl.textContent = state.shaderStats.compatibility ? t('Translating shaders in compatibility mode')
        : done >= total ? t('Finishing…') : t('Preparing shaders')
    } else if (!state.process.message || /^preparing shaders$/i.test(state.process.message.trim()) || /^starting/i.test(state.process.message.trim())) {
      msgEl.textContent = state.firstRunPending ? t('Scanning game shader archives…') : t('Scanning game shader archives (~1–2 min on first pass)…')
    } else {
      msgEl.textContent = backendText(state.process.message)
    }
  }

  if (pctEl) pctEl.textContent = pct != null ? `${pct}%` : '…'
  const eta = el('shader-eta')
  if (eta) {
    const elapsed = state.telemetry.startedAt ? Date.now() - state.telemetry.startedAt : 0
    eta.textContent = hasDeterminate && done > 0 && done < total && elapsed > 0
      ? t('About {0} left', formatDuration(Math.ceil(elapsed * (total - done) / done / 1000) * 1000))
      : hasDeterminate && done >= total ? t('Finishing…') : t('Estimating…')
  }
  if (track && fill) {
    if (pct == null) track.removeAttribute('aria-valuenow')
    else track.setAttribute('aria-valuenow', String(pct))
    track.classList.toggle('indeterminate', !hasDeterminate)
    fill.style.width = pct != null ? `${pct}%` : '34%'
  }

  if (cTrans) {
    cTrans.textContent =
      done != null && total != null ? t('{0} / {1}', done.toLocaleString(getLanguage()), total.toLocaleString(getLanguage())) : done != null ? done.toLocaleString(getLanguage()) : '—'
  }
  if (cCached) cCached.textContent = state.shaderStats.cached != null ? state.shaderStats.cached.toLocaleString(getLanguage()) : '—'
  if (cPipes) cPipes.textContent = state.shaderStats.pipelines != null ? state.shaderStats.pipelines.toLocaleString(getLanguage()) : '—'
  if (cElapsed) {
    cElapsed.textContent = state.telemetry.startedAt ? formatDuration(Date.now() - state.telemetry.startedAt) : '00:00'
  }
}

function isPlaying(): boolean {
  return !!state.process?.active && state.process.kind === 'play'
}

export function gameFileWarning(): string {
  return state.setupChecks.some(check => check.id === 'gamefiles' && check.status === 'bad')
    ? [t('Game files'), t('Fix needed')].join(' · ')
    : ''
}

function playHeading(): [string, string] {
  if (isPlaying()) return [t('Playing'), t('Changes here apply the next time you start the game. Press F10 in game to change settings now.')]
  if (showFirstRun()) return [t('Set up Moonshine'), firstRunSubtitle()]
  if (state.process?.active && state.process.kind === 'shaders') {
    return [t('Preparing shaders'), playWhenDone()
      ? t('The game starts when preparation finishes.')
      : t('You can change settings while shaders are prepared.')]
  }
  if (state.process?.crash) {
    return [t('The game closed unexpectedly'), '']
  }
  const warning = firstRunReady() && gameFileWarning()
  if (warning) return [warning, [t('System'), t('Health')].join(' → ')]
  const gpu = compactGpuName(state.hardware?.gpu)
  const vram = state.hardware?.vramBytes
  return [firstRunReady() ? t('Ready to play') : firstRunPlayHint(), vram ? t('{0} · {1} VRAM', gpu, formatBytes(vram)) : gpu]
}

function renderFactsBarInner(): string {
  const { recommended, pending, verified } = selectedRuntimes()
  const checked = state.runtimesChecked && !!recommended.length
  const gameProblem = gameFileWarning()
  const preparing = state.process?.active && state.process.kind === 'shaders'
  const ready = shadersReady()
  const fact = (id: string, status: 'ok' | 'warn' | 'idle', label: string, detail: string, action: string, button: string): string => `
    <div class="fact-item ${status}" id="fact-${id}">
      <span class="fact-mark" aria-hidden="true">${status === 'ok' ? icons.check : status === 'warn' ? icons.warn : icons.clock}</span>
      <div><h3>${esc(label)}</h3><p><bdi>${esc(detail)}</bdi></p></div>
      <button type="button" class="btn sm${id === 'shaders' && !ready ? '' : ' ghost'}" id="fact-action-${id}" ${action}
        aria-label="${esc(label)} · ${esc(button)}">${esc(button)}</button>
    </div>`
  return [
    fact('shaders', ready ? 'ok' : 'idle', t('Shaders'),
      preparing ? t('Preparing shaders') : ready ? t('Shaders ready') : t('Not checked'),
      preparing || ready ? 'data-tab="Logs"' : 'data-process="shaders"', preparing || ready ? t('Logs') : t('Prepare shaders')),
    fact('game', gameProblem ? 'warn' : 'ok', t('Game folder'), state.config.paths.gameDir,
      'data-jump-settings="launcher" data-focus-path="gameDir"', t('Change')),
    fact('runtimes', !checked ? 'idle' : pending.length ? 'warn' : 'ok', t('Runtimes'),
      checked ? t('{0}/{1} Verified', verified, recommended.length) : t('Not checked'), 'data-tab="Runtimes"', t('Show')),
  ].join('')
}

const lastFacts = new WeakMap<HTMLElement, string>()

function updateFactsBar(): void {
  const bar = el('play-facts')
  if (!bar) return
  bar.hidden = state.tab !== 'System' || state.subTab !== 'Health'
  if (bar.hidden) return
  el('health-title')!.textContent = playHeading()[0]
  el('health-note')!.textContent = shadersReady() ? '' : t('Preparing shaders first reduces stutter in new areas.')
  const html = renderFactsBarInner()
  if (lastFacts.get(bar) !== html) {
    replaceContent(bar, html)
    lastFacts.set(bar, html)
  }
}

export function graphicsSummary(): string {
  const profile = activeConsoleProfile()
  const up = settingValue('upscaler')
  const provider = up === 'default' ? (isNvidiaGpu() ? 'dlss' : 'fsr') : up
  const mode = displayChoice('upscaler_mode')
  return [
    t(consoleField.choices!.find(([id]) => id === profile)![1]),
    provider === 'off' ? 'TAAU' :
      formatChoiceLabel(provider) + ' ' + formatChoiceLabel(mode === 'default' ? defaultUpscalerMode(state.config.launch.console) : mode),
    formatChoiceLabel(outputSize(state.config.launch.console, state.config.launch.resolution, state.hardware, state.config.launch.ultrawide)),
  ].join(listSeparator())
}

/** Moonshine's home: the fork's own features, one switch each. */
function renderFeatureTiles(): string {
  const tile = (name: string, about: string, control: string): string => `
    <label class="feature-tile">
      <span class="feature-copy"><span class="feature-name">${esc(name)}</span><small>${esc(about)}</small></span>
      ${control}
    </label>`
  const title = (key: string, label: string): string =>
    renderSwitch('title-switch', key, label, settingValue(key) === 'on', state.hardwarePending)
  return `<div class="feature-grid">
    ${isNvidiaGpu() ? tile(t('DLSS 5'), t('Neural rendering on every frame. F11 switches it in the game.'), title('dlss_nr', 'DLSS 5'))
      + tile(t('Ray Reconstruction'), t('DLSS cleans up ray-traced reflections and shadows.'), title('ray_reconstruction', 'Ray Reconstruction')) : ''}
    ${tile(t('HDR'), t('HDR10 picture. Needs HDR turned on in Windows.'), title('hdr', 'HDR'))}
    ${tile(t('Smooth frame pacing'), t('Keeps frames evenly spaced when the game runs below the frame rate limit. May add a little input delay.'), title('frame_pacing', 'Smooth frame pacing'))}
    ${tile(t('YouTube in the game'), t('Your music as the car stereo and on the phone. F2, F3, F4.'),
      renderSwitch('option', 'tube', 'YouTube in the game', !!state.config.launch.tube))}
    ${state.hardware?.zen5 ? tile(t('Zen 5 engine'), t('The engine compiled for your Ryzen 9000 processor.'),
      renderSwitch('option', 'zen5Build', 'Zen 5 engine', !!state.config.launch.zen5Build)) : ''}
  </div>`
}

function generatorSelect(disabled: boolean): string {
  const options = segmentedTitleControls.frame_generator.filter(option => option.value !== 'dlss' || isNvidiaGpu())
  const current = settingValue('frame_generator')
  return `<div class="select-wrap generator-select">
    <select class="select-native" id="quick-generator" aria-label="${tx('Frame generator')}" data-setting="frame_generator"${disabled ? ' disabled' : ''}>
      ${options.map(option => `<option value="${esc(option.value)}"${current === option.value ? ' selected' : ''}>${tx(option.label)}</option>`).join('')}
    </select><span class="select-chevron">${icons.chevron}</span>
  </div>`
}

/** Moonshine's home: preset cards, the feature switches, then the few rows most players change. */
function renderQuickGraphicsInner(): string {
  const up = settingValue('upscaler')
  const fg = settingValue('frame_generation')
  const gen = settingValue('frame_generator')
  const generatorDisabled = getFieldDimState('frame_generator').disabled
  const preset = renderPresetCards()
  const pins = state.config.linux?.pins
  const pinned = t('Pinned in Settings → Launcher')
  const overrides = presetOverrides().length
    ? `<button type="button" class="link-btn" data-jump-settings="launcher" data-show-overrides>${tx('Launch overrides')}</button>` : ''
  const wantsXessFg = !generatorDisabled && gen === 'xess'
  // Launcher writes are loaded on startup. Only the in-game F10 menu
  // queues changes in the running process, even for When::Now settings.
  const row = (label: string, hint: string, control: string, note = ''): string => `
    <div class="quick-item">
      <div class="quick-copy">
        <span class="quick-label">${esc(label)}</span>
        ${hint ? `<small class="quick-hint">${esc(hint)}</small>` : ''}
      </div>
      <div class="quick-pair">${control}</div>
      ${note}
    </div>`
  return `${renderFitHint()}<div class="preset-block">
    ${preset.control}
    <p class="preset-hint">${esc(preset.hint)}${overrides}</p>
  </div>
  <h3 class="section-title sub">${tx('Features')}</h3>
  ${renderFeatureTiles()}
  <h3 class="section-title sub">${tx('Fine-tune')}</h3>
  <div class="quick-grid">
    ${row(t('Console profile'), t('Series S uses less video memory. Series X shows more detail.'), renderConsoleProfileControl())}
    ${row(t('Resolution'), '', renderResolutionSelectHtml('quick-resolution'))}
    ${row(t('Upscaler'), pins?.upscaler || pins?.upscaler_mode ? pinned : displayChoice('upscaler_mode') !== settingValue('upscaler_mode') && up !== 'off'
      ? t('DLAA is unavailable with these settings. Using Quality.') : '',
      renderSegmentedHtml('setting', 'upscaler', up, segmentedTitleControls.upscaler) +
        renderUpscalerModeSelectHtml('quick-upscaler-mode', up === 'off'),
      up === 'xess' && !wantsXessFg ? runtimeNote('xess') : '')}
    ${row(t('Frame generation'), pins?.frame_generation ? pinned : '',
      renderSegmentedHtml('setting', 'frame_generation', fg, frameGenerationOptions()) + generatorSelect(generatorDisabled),
      wantsXessFg ? runtimeNote('xess') : runtimeNote('dlss'))}
    ${row(t('FPS cap'), pins?.frame_rate ? pinned : '', renderSegmentedHtml('setting', 'frame_rate', settingValue('frame_rate'), segmentedTitleControls.frame_rate))}
  </div>`
}

function updateQuickGraphics(): void {
  // During setup the same presets and downloads are shown as steps.
  refreshFirstRun()
  const host = el('quick-graphics-body')
  if (host) replaceContent(host, renderQuickGraphicsInner())
  if (state.tab === 'Settings') views.drawSettingsTabContent()
  views.updateChrome()
}

/** Moonshine's home screen, or the guided setup until it is done. */
function renderPlay(): string {
  const setup = showFirstRun()
  return `
    <div class="play-stack">
      ${setup ? renderFirstRunSetup() : ''}
      ${!setup ? `<section class="quick-card" id="play-profiles" aria-label="${tx('Settings profile')}">${renderPlayProfiles()}</section>
      <section class="quick-card" aria-label="${tx('Quick graphics settings')}">
        <div class="section-head">
          <h2 class="section-title">${tx('Preset')}</h2>
          <span id="settings-sync-pill" class="sync-pill" role="status" hidden></span>
          <button type="button" class="link-btn" data-jump-settings="graphics">
            <span>${tx('All settings')}</span>${icons.arrowRight}
          </button>
        </div>
        <div id="quick-graphics-body">${renderQuickGraphicsInner()}</div>
      </section>` : ''}
    </div>`
}

export function launchNotices(): string {
  return `
      <section id="crash-card" tabindex="-1" aria-labelledby="crash-title" hidden></section>
      <div class="update-banner" id="update-banner" role="region" aria-label="${tx('Moonshine update')}" hidden></div>
      <div class="callout" id="shader-result" hidden>
        <p class="callout-text" id="shader-result-text" role="status"></p>
        <button type="button" class="btn sm ghost" data-action="dismiss-shader-result">${tx('Dismiss')}</button>
      </div>
      <div class="shader-drawer" id="shader-drawer" aria-label="${tx('Shader preparation')}" hidden>
        <div class="shader-drawer-top">
          <div class="shader-drawer-title">
            <span class="shader-drawer-msg" id="shader-msg">${tx('Starting…')}</span>
          </div>
        </div>
        <p class="callout-text" id="shader-compile-limit" role="status" hidden></p>
        <dl class="shader-counters">
          <div class="shader-counter"><dt id="shader-counter-label">${tx('Processed')}</dt><dd id="shader-c-translated">—</dd></div>
          <div class="shader-counter"><dt>${tx('Cached')}</dt><dd id="shader-c-cached">—</dd></div>
          <div class="shader-counter"><dt>${tx('Pipelines')}</dt><dd id="shader-c-pipelines">—</dd></div>
          <div class="shader-counter"><dt>${tx('Elapsed')}</dt><dd id="shader-c-elapsed">00:00</dd></div>
        </dl>
      </div>

      `
}

const playPage: Page = {
  render: renderPlay, restoreFocus: true,
  update() {
    if (showFirstRun()) updateFirstRunActions()
    const quick = el('quick-graphics-body')
    if (quick) quick.classList.toggle('playing', isPlaying())
  },
}

export {
  ingestLogMetrics,
  playPage,
  resetLiveMetrics,
  updateFactsBar,
  playHeading,
  updateQuickGraphics,
  updateShaderDrawer,
}
