# Builds a VODKA settings.ini from the option table in the source (crates/larp-game/src/settings.rs):
# every key of the table in its order, with the value from -Want or `default`, each checked against the
# option's listed choices. Keys the file does not take (given at launch, ini-only) are left out.
param(
    [Parameter(Mandatory)][string]$Source,
    [Parameter(Mandatory)][string]$Out
)
$ErrorActionPreference = 'Stop'
$text = Get-Content -LiteralPath $Source -Raw
$start = $text.IndexOf('pub const SETTINGS: &[Setting] = &[')
$end = $text.IndexOf('#[cfg(test)]', $start)
$table = $text.Substring($start, $end - $start)

$str = '"((?:[^"\\]|\\.)*)"'
$named = @{
    SWITCH        = @('off', 'on')
    QUALITY       = @('low', 'medium', 'high', 'ultra')
    DRAW_SCALE    = @('20%', '30%', '40%', '50%', '60%', '70%', '80%', '90%', '100%', '125%', '150%')
    DENSITY_SCALE = @('0%', '10%', '25%', '40%', '50%', '65%', '75%', '85%', '100%', '125%', '150%')
    PANEL_SCALES  = @('75%', '100%', '125%', '150%', '200%')
    NR_STRENGTH   = @('0.0', '0.2', '0.3', '0.4', '0.5', '0.6', '0.7', '0.8', '0.9', '1.0', '1.25', '1.5', '2.0')
}
function Get-Choices([string]$expr) {
    $expr = $expr.Trim()
    if ($named.ContainsKey($expr)) { return , $named[$expr] }
    if ($expr -match '^degrees!\[') { return , @([regex]::Matches($expr, '\d+') | ForEach-Object Value) }
    $found = @([regex]::Matches($expr, 'c\(' + $str) | ForEach-Object { $_.Groups[1].Value })
    if (-not $found) { throw "choices not read: $expr" }
    return , $found
}
function Unescape([string]$s) { $s.Replace('\\', '\').Replace('\"', '"') }

$settings = New-Object System.Collections.Generic.List[object]
# Setting { ... } blocks and untested(...) lines, in the table's order.
$pattern = '(?s)Setting \{\s*key: ' + $str + ',\s*page: Page::(\w+),\s*label: ' + $str + ',\s*about: ' + $str +
    ',.*?target: (.*?),\s*choices: (.*?),\s*when: .*?env: (Some\("\w+"\)|None),\s*\}' +
    '|untested\(' + $str + ', ' + $str + ', ' + $str + ', 0x[0-9a-f]+, Kind::\w+, (.*?), When::'
foreach ($m in [regex]::Matches($table, $pattern)) {
    if ($m.Groups[1].Success) {
        $settings.Add([pscustomobject]@{
            Key = $m.Groups[1].Value; Page = $m.Groups[2].Value.ToLower(); Label = Unescape $m.Groups[3].Value
            About = Unescape $m.Groups[4].Value; Target = $m.Groups[5].Value; Choices = Get-Choices $m.Groups[6].Value
            Env = if ($m.Groups[7].Value -match '"(\w+)"') { $Matches[1] } else { $null }
        })
    } else {
        $settings.Add([pscustomobject]@{
            Key = $m.Groups[8].Value; Page = 'untested'; Label = Unescape $m.Groups[9].Value
            About = Unescape $m.Groups[10].Value; Target = 'Field'; Choices = Get-Choices $m.Groups[11].Value; Env = $null
        })
    }
}
$expected = ([regex]::Matches($table, '(?m)^\s*(Setting \{|untested\()')).Count
if ($settings.Count -ne $expected) { throw "read $($settings.Count) options, the table has $expected" }

# What is asked for. Every option with the title's four quality levels gets `ultra`.
$want = [ordered]@{
    hdr = 'on'; frame_rate = '60'; upscaler = 'dlss'; upscaler_mode = 'quality'; upscaler_sharpening = '0.4'
    ray_reconstruction = 'on'; frame_generation = '2x'; frame_generator = 'dlss'; texture_detail = 'full'
    draw_scale = '150%'
    desired_fps = '60'; graphics_quality_preset = '3'
    async_compute_enabled = 'on'; damage_models_enabled = 'on'; rt_lod_light_shadows = 'on'; rt_dynamic_shadows = 'on'
    shadow_alpha_tinted_shadows = 'on'; shadow_long_shadows = 'on'; shadow_particle_shadows = 'on'
    tree_tessellation_enabled = 'on'; volumetrics_raymarch_resolution_unclamped = 'on'; water_reflection_ssr = 'on'
    map_msaa = 'on'; vrs_enabled = 'off'
    decoration_resolution_shift = '0'; directional_screen_space_shadow_quality = '3'
    tex_lod_scale_slod2 = '32'; tex_lod_scale_slod3 = '64'; tex_lod_scale_slod4 = '128'
    lens_flares_screen_res_div_exponent = '0'; ssro_sample_count = '8'; vehicle_hd_count = '8'
    water_reflection_res_x = '2048'; water_reflection_res_y = '1024'; world_height_shadow_quality = '3'
    # DLSS 5 Neural Rendering (a build with skuza-oss/vodka PR #272): on, at 2/3 of the 4K output's size.
    dlss_nr = 'on'; dlss_nr_scale = '0.67'
}
$quality = $named.QUALITY -join ','
foreach ($s in $settings) {
    if (($s.Choices -join ',') -eq $quality -and -not $want.Contains($s.Key)) { $want[$s.Key] = 'ultra' }
}
foreach ($k in $want.Keys) {
    $s = $settings | Where-Object Key -eq $k
    if (-not $s) { throw "no option named $k" }
    if ($s.Choices -notcontains $want[$k]) { throw "$k = $($want[$k]) is not one of: $($s.Choices -join ', ')" }
}

$lines = New-Object System.Collections.Generic.List[string]
$lines.Add("; VODKA's settings for this title: the title's graphics settings and the layer's own options.")
$lines.Add('; `default` leaves the title''s own value (the layer''s, for one of the layer''s options). The menu over the')
$lines.Add('; game (F10) shows the same options and writes each change here. An environment variable that sets the')
$lines.Add('; same thing wins over this file. Written 2026-12-13 with every quality option at its highest value.')
$set = 0
foreach ($page in 'picture', 'untested') {
    $lines.Add('')
    if ($page -eq 'picture') { $lines.Add("; Settings whose effect was read in the title's code.") }
    else { $lines.Add('; Untested: settings the title reads whose effect on this host is not known. Quality levels: low, medium, high, ultra.') }
    $lines.Add("[$page]")
    foreach ($s in $settings | Where-Object Page -eq $page) {
        # Given at the launch (the output size) or kept out of the listed options (frame warp): not in the file.
        if ($s.Target -match 'OutputSize|FrameWarp') { continue }
        $value = if ($want.Contains($s.Key)) { $set++; $want[$s.Key] } else { 'default' }
        $lines.Add('')
        $lines.Add("; $($s.Label). $($s.About)")
        $tail = "; Values: default, $($s.Choices -join ', ')."
        if ($s.Env) { $tail += " $($s.Env) wins over it." }
        $lines.Add($tail)
        $lines.Add("$($s.Key) = $value")
    }
}
[IO.File]::WriteAllText($Out, ($lines -join "`r`n") + "`r`n", (New-Object Text.UTF8Encoding $false))
"options in the table: $($settings.Count); written: $(($lines | Where-Object { $_ -match '^\w+ = ' }).Count); set to a value: $set; left at default: $((($lines | Where-Object { $_ -match ' = default$' }).Count))"
