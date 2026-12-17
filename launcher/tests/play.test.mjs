import assert from 'node:assert/strict'
import test from 'node:test'
import { runInNewContext } from 'node:vm'
import ts from 'typescript'
import { advancedEngineFields, graphicsTabFields, hdrSliderFields, postfxFields, upscalingTabFields, worldFields } from '../src/controls.ts'
import { ShaderStats } from '../src/shaderStats.ts'
import { launcherScript, statements } from './launcher-source.mjs'

// Exercise the actual page logic, mocking only the host, storage and queues.
const names = ['getFieldDimState', 'runAction', 'upscalingPresetLabel', 'applyGraphicsPreset', 'applyBestPreset', 'applyPreset', 'presetOverrides', 'upscalingPreset', 'graphicsPresets', 'runsDlss5', 'suggestedPreset',
  'displayResolution', 'adoptDisplayResolution', 'renderResolutionSelectHtml', 'defaultResolutionLabel', 'isSeriesS',
  'showFirstRun', 'requiredSetupFailure', 'firstRunReady', 'firstRunPlayReady', 'firstRunPlayHint', 'firstRunSubtitle',
  'matchesPreset', 'graphicsSnapshot', 'settingValue', 'formatChoiceLabel', 'beginPreparation', 'finishPreparation',
  'setPlayWhenDone', 'playWhenDone', 'preparationInputs', 'preparationPaths', 'shadersReady', 'isPlaying',
  'playHeading', 'statusText', 'updateTopbarLiveChip', 'updateActionbar', 'updateShaderDrawer', 'runtimeNote', 'dlssFgStackState',
  'requestPlayAfterFocus', 'renderFactsBarInner']
const variables = ['TITLE_CASE', 'profiles', 'snapshotKey', 'snapshot', 'activeInputs', 'preparedInputs', 'launchAfter', 'focusAfterStart']
const parts = statements.filter(node =>
  (ts.isFunctionDeclaration(node) && names.includes(node.name?.text)) ||
  (ts.isVariableStatement(node) && variables.includes(node.declarationList.declarations[0].name.getText())))
assert.equal(parts.length, names.length + variables.length)
const script = launcherScript(parts.map(node => node.getText().replace(/^export /, '')).join('\n'))

function fixture(nvidia = true, gpu = nvidia ? 'NVIDIA GeForce RTX 5090' : 'AMD Radeon RX 9070 XT', vramGb = nvidia ? 32 : 16) {
  const elements = {}
  const writes = []
  const state = {
    advancedEngineFields, graphicsTabFields, hdrSliderFields, postfxFields, upscalingTabFields, worldFields, elements, writes,
    ready: true, hardwarePending: false, values: { frame_rate: '40' }, pendingSettingWrites: {},
    config: { launch: { console: 'series-s', resolution: '1920x1080' }, paths: { cacheDir: 'cache' } },
    shaderStats: new ShaderStats(), telemetry: { startedAt: 1000 }, Date: { now: () => 11000 },
    setupChecks: [], selectedRuntimes: () => ({ pending: [], recommended: [] }),
    hardware: { gpu, vramBytes: vramGb * 2 ** 30 }, formatBytes: bytes => `${bytes} B`,
    isNvidiaGpu: () => nvidia, compactGpuName: () => 'GPU', refreshSettingsViewPreservingFocus() {},
    el: id => elements[id], icons: { play: 'play', stop: 'stop' }, esc: String, tx: String,
    t: (key, ...values) => key.replace(/\{(\d+)\}/g, (_, index) => values[index]),
    pathsReady: () => true, getLanguage: () => 'en', formatDuration: ms => String(ms),
    saveConfig: async () => { writes.push('config') },
    flushSettingWrites() { writes.push({ ...state.pendingSettingWrites }); state.pendingSettingWrites = {} },
  }
  runInNewContext(script, state)
  return state
}

test('presets use one batch, preserve resolution and cap, and describe actual GPU choices', () => {
  for (const nvidia of [true, false]) {
    const s = fixture(nvidia)
    for (const [id, mode, draw, density] of [
      ['performance', 'performance', '80%', '65%'], ['balanced', 'quality', '100%', '100%'],
      ['high', 'quality', '100%', '100%'], ['quality', 'native', '125%', '100%'],
    ]) {
      s.applyGraphicsPreset(id)
      const [config, batch] = s.writes.splice(0)
      assert.equal(config, 'config')
      assert.equal(s.writes.length, 0)
      assert.equal(batch.frame_generation, '2x')
      assert.equal(batch.frame_generator, nvidia ? 'dlss' : 'fsr')
      assert.equal(batch.upscaler, batch.frame_generator)
      assert.equal(batch.upscaler_mode, mode)
      assert.equal(batch.draw_scale, draw)
      assert.equal(batch.crowd_density, density)
      assert.equal(batch.traffic_density, density)
      assert.equal(batch.reflex, nvidia ? 'on' : undefined)
      assert.equal(s.config.launch.useMfgUnlocker, nvidia ? true : undefined)
      assert.equal(s.config.launch.console, id === 'quality' || id === 'high' ? 'series-x' : 'series-s')
      assert.equal(s.config.launch.resolution, '1920x1080')
      assert.equal(s.values.frame_rate, '40')
      const selected = s.graphicsPresets().find(s.matchesPreset)
      assert.equal(selected.id, id)
      assert.match(selected.description, nvidia ? /DLSS FG 2×/ : /FSR FG 2×/)
      assert.ok(selected.description.includes(draw) && selected.description.includes(density))
      assert.doesNotMatch(selected.description, /Gi?B/)
      if (!nvidia) assert.doesNotMatch(selected.description, /Reflex|DLAA|MFG/)
    }
  }
})

test('individual changes clear the preset and the Settings shortcut remains limited to upscaling', () => {
  const s = fixture()
  s.hardwarePending = true
  s.applyGraphicsPreset('quality')
  assert.deepEqual(s.writes, [])
  s.hardwarePending = false
  s.applyGraphicsPreset('balanced')
  for (const [target, key, value] of [[s.config.launch, 'resolution', 'default'], [s.config.launch, 'console', 'series-x'],
    [s.values, 'frame_rate', '60'], [s.values, 'upscaler', 'fsr'], [s.values, 'motion_blur', 'off'], [s.values, 'taa', '0']]) {
    const previous = target[key]
    target[key] = value
    assert.equal(s.graphicsPresets().find(s.matchesPreset), undefined, key)
    if (previous == null) delete target[key]
    else target[key] = previous
    assert.equal(s.graphicsPresets().find(s.matchesPreset).id, 'balanced')
  }
  s.applyBestPreset()
  assert.deepEqual(s.writes.at(-1), {
    upscaler: 'dlss', upscaler_mode: 'quality', frame_generator: 'dlss', frame_generation: '2x', reflex: 'on',
  })
})

test('Play when done is consumed once and only a successful current run establishes readiness', () => {
  const s = fixture()
  assert.equal(s.shadersReady(), false)
  assert.equal(s.playHeading()[0], 'Play')
  assert.match(s.renderFactsBarInner(), /Shaders · Not checked/)
  s.beginPreparation()
  s.setPlayWhenDone(true)
  s.process = { kind: 'shaders', active: false }
  s.shaderStats.ingest('prepared 5/5 shaders (3 cached, 2 newly translated, 3 pipelines, 0 skipped)')
  assert.equal(s.finishPreparation(), true)
  assert.equal(s.shadersReady(), true)
  assert.equal(s.playHeading()[0], 'Ready to play')
  assert.match(s.renderFactsBarInner(), /Shaders ready/)
  assert.equal(s.playWhenDone(), false)
  assert.equal(s.finishPreparation(), false)
  s.values.depth_of_field = 'off'
  assert.equal(s.shadersReady(), false)
})

test('cancelling, failure, compatibility, incomplete output and changed paths never auto-launch', () => {
  for (const change of [
    s => { s.process.cancelled = true }, s => { s.process.failed = true }, s => { s.stopping = true },
    s => { s.shaderStats.compatibility = true }, s => { s.shaderStats.ingest('PROGRESS 3/10') },
    s => { s.config.paths.cacheDir = 'changed' }, s => { s.config.paths.gameDir = 'changed' },
  ]) {
    const s = fixture()
    s.beginPreparation()
    s.setPlayWhenDone(true)
    s.process = { kind: 'shaders', active: false }
    change(s)
    assert.equal(s.finishPreparation(), false)
    assert.equal(s.playWhenDone(), false)
    assert.equal(s.shadersReady(), false)
  }
})

test('shader drawer distinguishes preparation, compatibility translation and finishing', () => {
  const s = fixture()
  s.firstRunPending = false
  const drawer = {}, message = {}, cached = {}, result = {}, summary = {}
  Object.assign(s.elements, {
    'shader-drawer': drawer, 'shader-msg': message, 'shader-c-cached': cached,
    'shader-result': result, 'shader-result-text': summary,
  })
  s.process = { kind: 'shaders', active: true }
  const log = text => {
    assert.ok(s.shaderStats.ingest(text))
    s.updateShaderDrawer()
  }
  log('PROGRESS 2/5')
  assert.equal(drawer.hidden, false)
  assert.equal(message.textContent, 'Preparing shaders')
  assert.doesNotMatch(cached.textContent, /[0-9%]/)
  log('PROGRESS 5/5')
  assert.equal(message.textContent, 'Finishing…')
  log('prepared 5/5 shaders (3 cached, 2 newly translated, 3 pipelines, 0 skipped)')
  assert.equal(cached.textContent, '3')
  s.process.active = false
  s.shaderResult = { interrupted: false }
  s.updateShaderDrawer()
  assert.equal(drawer.hidden, true)
  assert.equal(result.hidden, false)
  assert.match(summary.textContent, /Cached 3 · Newly translated 2/)

  s.process = { kind: 'shaders', active: true }
  s.shaderResult = undefined
  s.shaderStats = new ShaderStats()
  log('programs 2 translated of 5')
  assert.equal(message.textContent, 'Translating shaders in compatibility mode')
  s.process = { kind: 'play', active: true }
  s.updateShaderDrawer()
  assert.equal(drawer.hidden, true)
})

test('footer has no idle status, can cancel with missing data, and estimates remaining time off Play', () => {
  const s = fixture()
  assert.equal(s.statusText(), '')
  assert.equal(s.playHeading()[0], 'Play')
  s.firstRunPending = true
  assert.deepEqual([...s.playHeading()], ['Set up Moonshine', 'Moonshine finds most things on its own.'])
  assert.equal(s.statusText(), '')
  s.firstRunPending = false
  s.ready = false
  assert.equal(s.statusText(), 'Finish setup to play')
  s.process = { kind: 'shaders', active: true }
  for (const id of ['topbar-launch', 'launch-more', 'prepare-play', 'shader-progress', 'play-after-label', 'play-after', 'shader-pct', 'shader-eta']) {
    s.elements[id] = { classList: { toggle() {} } }
  }
  s.updateActionbar()
  assert.match(s.elements['topbar-launch'].innerHTML, /Cancel/)
  assert.equal(s.elements['topbar-launch'].disabled, false)
  assert.equal(s.elements['play-after'].disabled, true)
  assert.equal(s.elements['shader-eta'].textContent, 'Estimating…')
  s.shaderStats.ingest('PROGRESS 2/5')
  s.updateActionbar()
  assert.equal(s.elements['shader-pct'].textContent, '40%')
  assert.equal(s.elements['shader-eta'].textContent, 'About 15000 left')
  s.ready = true
  s.process = { kind: 'play', active: true }
  assert.equal(s.playHeading()[1], 'Changes here apply the next time you start the game. Press F10 in game to change settings now.')
  assert.equal(s.statusText(), 'Running · 10000')
  s.process = { kind: 'play', active: false, failed: true, crash: {} }
  assert.deepEqual([...s.playHeading()], ['The game closed unexpectedly', ''])
  s.process.crash = null
  assert.equal(s.playHeading()[0], 'Play')
})

test('first run keeps a secondary menu and keyboard preparation focuses the checkbox only once', () => {
  for (const moved of [false, true]) {
    const s = fixture()
    const doc = s.document = { body: {} }
    for (const id of ['topbar-launch', 'launch-more', 'prepare-play', 'shader-progress', 'play-after-label', 'play-after']) {
      s.elements[id] = { classList: { toggle(key, on) { this[key] = on } }, focus() { doc.activeElement = this } }
    }
    s.ready = false
    s.updateActionbar()
    assert.equal(s.elements['topbar-launch'].disabled, true)
    assert.equal(s.elements['launch-more'].disabled, false)
    assert.equal(s.elements['launch-more'].classList.primary, false)
    s.ready = true
    s.requestPlayAfterFocus()
    s.starting = true
    s.updateActionbar()
    s.setPlayWhenDone(true)
    s.starting = false
    s.updateActionbar()
    const before = doc.activeElement = moved ? {} : doc.body
    s.process = { active: true, kind: 'shaders' }
    s.updateActionbar()
    assert.equal(doc.activeElement, moved ? before : s.elements['play-after'])
    doc.activeElement = doc.body
    s.updateActionbar()
    assert.equal(doc.activeElement, doc.body)
  }
})

test('busy footer identifies the package and percentage regardless of prior failures', () => {
  const s = fixture()
  s.process = { active: false, failed: true }
  s.runtimeBusy = true
  s.packages = [{ id: 'fsr', title: 'AMD FidelityFX FSR' }]
  s.runtimeProgress = { id: 'fsr', message: 'Downloading', bytes: 6, total: 10 }
  assert.equal(s.statusText(), 'Installing · AMD FidelityFX FSR · 60%')
})

test('inline downloads require a known missing runtime and never offer DLSS on another GPU', () => {
  const s = fixture(true, 'NVIDIA GeForce RTX 4070 Ti SUPER', 16)
  assert.equal(s.runtimeNote('dlss'), '')
  s.runtimesChecked = true
  s.packages = [{ id: 'xess', status: 'Missing' }]
  s.values.frame_generator = 'dlss'
  assert.equal(s.runtimeNote('dlss'), '')
  s.values.frame_generation = '3x'
  assert.match(s.runtimeNote('dlss'), /data-action="install-dlss-fg"/)
  assert.match(s.runtimeNote('xess'), /data-runtime="xess"/)
  s.packages = ['streamline', 'mfg', 'dlss', 'xess'].map(id => ({ id, status: 'Verified' }))
  assert.equal(s.runtimeNote('dlss'), '')
  assert.equal(s.runtimeNote('xess'), '')
  s.isNvidiaGpu = () => false
  s.packages = [{ id: 'mfg', status: 'Missing' }]
  assert.equal(s.runtimeNote('dlss'), '')
})

test('an RTX 50 card is asked for Streamline alone, never for the unlocker', () => {
  const s = fixture()
  s.runtimesChecked = true
  s.hardware = { ...s.hardware, gpu: 'NVIDIA GeForce RTX 5090' }
  Object.assign(s.values, { frame_generator: 'dlss', frame_generation: '4x' })
  s.packages = [{ id: 'dlss', status: 'Verified' }, { id: 'streamline', status: 'Verified' }, { id: 'mfg', status: 'Missing' }]
  assert.equal(s.runtimeNote('dlss'), '')
  s.packages[1].status = 'Missing'
  const note = s.runtimeNote('dlss')
  assert.match(note, /data-runtime="streamline"/)
  assert.doesNotMatch(note, /RTX 20|install-dlss-fg/)
})

test('Play and Settings install only missing components and preserve a custom graphics mix', async () => {
  for (const tab of ['Play', 'Settings']) {
    const s = fixture(true, 'NVIDIA GeForce RTX 4070 Ti SUPER', 16)
    s.tab = tab
    s.runtimesChecked = true
    s.packages = [{ id: 'dlss', status: 'Verified' }, { id: 'mfg', status: 'Installed' }, { id: 'streamline', status: 'Missing' }]
    s.config.launch.useMfgUnlocker = false
    Object.assign(s.values, {
      frame_generation: '3x', frame_generator: 'dlss', upscaler: 'fsr', upscaler_mode: 'performance', reflex: 'off',
    })
    const before = structuredClone([s.config, s.values])
    const installs = []
    s.installRuntimeIds = async ids => {
      installs.push(...ids)
      for (const pkg of s.packages) if (ids.includes(pkg.id)) pkg.status = 'Verified'
    }
    const note = s.runtimeNote('dlss')
    assert.match(note, /Until they're installed, the game uses FSR/)
    assert.equal(note.match(/data-action="install-dlss-fg"/g)?.length, 1)
    await s.runAction('install-dlss-fg', { dataset: {} })
    assert.deepEqual(installs, ['streamline', 'mfg'])
    assert.deepEqual([s.config, s.values], before)
    assert.deepEqual(s.writes, [])
    assert.equal(s.runtimeNote('dlss'), '')
    await s.runAction('apply-best-preset')
    assert.equal(s.config.launch.useMfgUnlocker, true)
    assert.equal(s.values.frame_generation, '2x')
    assert.equal(s.writes.length, 2)
  }
})

test('N05 presets describe, write and match the effective values with pinned frame generation', () => {
  for (const nvidia of [true, false]) {
    const s = fixture(nvidia)
    s.config.linux = { pins: { frame_generation: 'off' } }
    s.definitions = new Map([['frame_generation', { label: 'Frame generation' }]])
    const feedback = []
    const flush = s.flushSettingWrites
    s.flushSettingWrites = label => { feedback.push(label); flush() }
    s.applyBestPreset()
    s.applyGraphicsPreset('balanced')
    const selected = s.graphicsPresets().find(s.matchesPreset)
    assert.equal(selected.id, 'balanced')
    for (const text of [selected.description, ...feedback]) {
      assert.doesNotMatch(text, /2[×x]/)
      assert.match(text, /Unchanged by preset · Frame generation: Off/)
    }
    assert.equal(feedback.length, 2)
    for (const changes of s.writes.filter(write => typeof write === 'object')) {
      assert.equal('frame_generation' in changes, false)
      assert.equal(changes.upscaler, nvidia ? 'dlss' : 'fsr')
    }
    assert.equal(s.settingValue('frame_generation'), 'off')
    delete s.config.linux.pins.frame_generation
    s.applyBestPreset()
    assert.equal(s.settingValue('frame_generation'), '2x')
    assert.match(feedback.at(-1), /2×/)
  }
})

test('DLSS 5 presets are offered on RTX 50 cards only and leaving one turns DLSS 5 off', () => {
  const s = fixture()
  assert.equal(s.graphicsPresets().map(p => p.id).join(), 'performance,balanced,high,quality,fidelity,ultimate')
  s.applyGraphicsPreset('ultimate')
  assert.equal(s.values.dlss_nr, 'on')
  assert.equal(s.values.dlss_nr_preset, 'A (main)')
  assert.equal(s.values.dlss_nr_hdr_bridge, 'on')
  assert.equal(s.values.frame_generation, '4x')
  assert.equal(s.values.draw_scale, '150%')
  const ultimate = s.graphicsPresets().find(s.matchesPreset)
  assert.equal(ultimate.id, 'ultimate')
  assert.match(ultimate.description, /DLSS 5/)
  s.applyGraphicsPreset('balanced')
  assert.equal(s.values.dlss_nr, 'off')
  assert.equal(s.values.frame_generation, '2x')
  assert.equal(s.graphicsPresets().find(s.matchesPreset).id, 'balanced')
  const other = fixture(false)
  assert.equal(other.graphicsPresets().map(p => p.id).join(), 'performance,balanced,high,quality')
  other.applyGraphicsPreset('balanced')
  assert.equal(other.values.dlss_nr, undefined)
  // An RTX 40 card cannot load DLSS 5's signed model: no card offers it, and every preset still says it is off.
  const rtx40 = fixture(true, 'NVIDIA GeForce RTX 4070 Ti SUPER', 16)
  assert.equal(rtx40.graphicsPresets().map(p => p.id).join(), 'performance,balanced,high,quality')
  rtx40.applyGraphicsPreset('high')
  assert.equal(rtx40.values.dlss_nr, 'off')
  assert.equal(rtx40.values.frame_generation, '2x')
  assert.equal(rtx40.values.upscaler_mode, 'quality')
  assert.equal(rtx40.config.launch.console, 'series-x')
  assert.equal(rtx40.config.launch.useMfgUnlocker, true)
})

test('the suggested preset follows the card: DLSS 5 on RTX 50 only, Series X from 20 GB', () => {
  for (const [nvidia, gpu, gb, want] of [
    [true, 'NVIDIA GeForce RTX 5090', 31.5, 'ultimate'], [true, 'NVIDIA GeForce RTX 5080', 15.9, 'fidelity'],
    [true, 'NVIDIA GeForce RTX 5070', 11.9, 'balanced'], [true, 'NVIDIA GeForce RTX 4090', 23.9, 'high'],
    [true, 'NVIDIA GeForce RTX 4070 Ti SUPER', 15.9, 'balanced'], [true, 'NVIDIA GeForce RTX 4070 Ti', 11.9, 'balanced'],
    [true, 'NVIDIA GeForce RTX 3060 Ti', 7.9, 'balanced'], [true, 'NVIDIA GeForce GTX 1660', 5.9, 'performance'],
    [false, 'AMD Radeon RX 7900 XTX', 23.9, 'high'], [false, 'AMD Radeon RX 9070 XT', 15.9, 'balanced'],
  ]) {
    const s = fixture(nvidia, gpu, gb)
    assert.equal(s.suggestedPreset(), want, gpu)
    assert.ok(s.graphicsPresets().some(p => p.id === want), gpu)
  }
  const pending = fixture()
  pending.hardwarePending = true
  assert.equal(pending.suggestedPreset(), null)
})

test('a new setup starts at the main display size below 4K, and the size list marks the display', () => {
  const sizes = ['3840x2160', '3440x1440', '2560x1440', '1920x1080', '1280x720']
  const setup = (display, { firstRun = true, resolution = 'default' } = {}) => {
    const s = fixture(true, 'NVIDIA GeForce RTX 4070 Ti', 12)
    s.definitions = new Map([['resolution', { choices: sizes }]])
    s.boot = { firstRun }
    s.icons.chevron = ''
    s.hardware.display = display
    s.config.launch.resolution = resolution
    return s
  }
  for (const [display, want] of [
    [[2560, 1440], '2560x1440'], [[3440, 1440], '3440x1440'], [[1920, 1080], '1920x1080'],
    // A 4K display keeps the console profile's own size, and so does one the game has no size for.
    [[3840, 2160], 'default'], [[3120, 1440], 'default'], [null, 'default'],
  ]) {
    const s = setup(display)
    s.adoptDisplayResolution()
    assert.equal(s.config.launch.resolution, want, String(display))
  }
  // Never on an existing install, and never over a size the player chose.
  const existing = setup([2560, 1440], { firstRun: false })
  existing.adoptDisplayResolution()
  assert.equal(existing.config.launch.resolution, 'default')
  const chosen = setup([2560, 1440], { resolution: '1920x1080' })
  chosen.adoptDisplayResolution()
  assert.equal(chosen.config.launch.resolution, '1920x1080')

  const html = setup([2560, 1440]).renderResolutionSelectHtml('quick-resolution')
  assert.match(html, /<option value="2560x1440">2560×1440 · your display<\/option>/)
  assert.equal(html.match(/your display/g).length, 1)
  assert.doesNotMatch(setup([3120, 1440]).renderResolutionSelectHtml('quick-resolution'), /your display/)
})
