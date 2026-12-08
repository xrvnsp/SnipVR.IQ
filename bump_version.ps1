param(
    [Parameter(Mandatory=$true)]
    [string]$Version
)
$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $MyInvocation.MyCommand.Path

# 1. src-tauri/tauri.conf.json
$confPath = Join-Path $Root "src-tauri\tauri.conf.json"
$conf = Get-Content $confPath -Raw | ConvertFrom-Json
$conf.version = $Version
$conf | ConvertTo-Json -Depth 10 | Set-Content $confPath -Encoding UTF8

# 2. src-tauri/Cargo.toml
$cargoPath = Join-Path $Root "src-tauri\Cargo.toml"
$cargo = Get-Content $cargoPath -Raw
$cargo = [regex]::Replace($cargo, '(?m)^version\s*=\s*"[^"]+"', "version = `"$Version`"", 1)
Set-Content $cargoPath $cargo -Encoding UTF8 -NoNewline

# 3. ui/app.js APP_VERSION
$jsPath = Join-Path $Root "ui\app.js"
$js = Get-Content $jsPath -Raw
$js = [regex]::Replace($js, 'const APP_VERSION\s*=\s*"[^"]+";', "const APP_VERSION = `"$Version`";", 1)
Set-Content $jsPath $js -Encoding UTF8 -NoNewline

Write-Host "Updated SnipVR.IQ version to v$Version!" -ForegroundColor Green
Write-Host "Next steps:" -ForegroundColor Cyan
Write-Host "  1. Add notes to CHANGELOG.md"
Write-Host "  2. Push to GitHub & create tag: git tag v$Version && git push origin v$Version"
