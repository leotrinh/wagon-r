# Publish the built installer as a GitHub release with the auto-update feed.
# Usage (after `npx tauri build` with TAURI_SIGNING_PRIVATE_KEY set):
#   powershell -File scripts\release.ps1 -Notes notes.md
# Uploads: Wagon_R_<v>_x64-setup.exe, Wagon_R_x64-setup.exe (stable name for
# the website's Download button) and latest.json (read by the in-app updater).
param([Parameter(Mandatory)] [string] $Notes)
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
$v = (Get-Content "$root\src-tauri\tauri.conf.json" -Raw | ConvertFrom-Json).version
$b = "$root\src-tauri\target\release\bundle\nsis"
$exe = "$b\Wagon R_${v}_x64-setup.exe"
if (!(Test-Path "$exe.sig")) { throw "no signature for $exe - build with TAURI_SIGNING_PRIVATE_KEY set" }
$out = Join-Path $env:TEMP "wagonr-release-$v"; New-Item -ItemType Directory -Force $out | Out-Null
$asset = "Wagon_R_${v}_x64-setup.exe"
Copy-Item $exe "$out\$asset" -Force
Copy-Item $exe "$out\Wagon_R_x64-setup.exe" -Force
$feed = [ordered]@{
  version  = $v
  notes    = "See https://github.com/leotrinh/wagon-r/releases/tag/v$v"
  pub_date = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
  platforms = [ordered]@{ "windows-x86_64" = [ordered]@{
    signature = (Get-Content "$exe.sig" -Raw).Trim()
    url = "https://github.com/leotrinh/wagon-r/releases/download/v$v/$asset" } }
}
[IO.File]::WriteAllText("$out\latest.json", ($feed | ConvertTo-Json -Depth 5), (New-Object Text.UTF8Encoding $false))
gh release create "v$v" "$out\$asset" "$out\Wagon_R_x64-setup.exe" "$out\latest.json" --repo leotrinh/wagon-r --target main --title "Wagon R v$v" --notes-file $Notes
foreach ($u in "latest.json", $asset, "Wagon_R_x64-setup.exe") {
  $code = (Invoke-WebRequest "https://github.com/leotrinh/wagon-r/releases/latest/download/$u" -Method Head -UseBasicParsing).StatusCode
  "$code $u"
}
