<#
.SYNOPSIS
  构建 LitHub 并把二进制与 SKILL.md 安装到 agent 技能目录。

.EXAMPLE
  .\scripts\install-skill.ps1 -Target "$env:USERPROFILE\.skills-manager\skills\lithub"

.EXAMPLE
  .\scripts\install-skill.ps1 -Target "C:\Users\me\.trae-cn\skills\lithub" -SkipBuild
#>
param(
    [Parameter(Mandatory = $true)]
    [string]$Target,

    [switch]$SkipBuild
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

if (-not $SkipBuild) {
    Write-Host "==> cargo build --release" -ForegroundColor Cyan
    Push-Location $root
    try {
        cargo build --release
        if ($LASTEXITCODE -ne 0) { throw "cargo build 失败（exit $LASTEXITCODE）" }
    }
    finally {
        Pop-Location
    }
}

$exe = Join-Path $root 'target\release\lithub.exe'
if (-not (Test-Path $exe)) { throw "找不到构建产物：$exe" }

$binDir = Join-Path $Target 'bin'
New-Item -ItemType Directory -Force -Path $binDir | Out-Null

Copy-Item $exe $binDir -Force
Copy-Item (Join-Path $root 'skills\lithub\SKILL.md') (Join-Path $Target 'SKILL.md') -Force

Write-Host "==> 已安装到 $Target" -ForegroundColor Green
Write-Host "    $(Join-Path $binDir 'lithub.exe')"
Write-Host "    $(Join-Path $Target 'SKILL.md')"
Write-Host ""
Write-Host "若该技能目录正被客户端占用（lithub 进程在跑），重启客户端后生效。" -ForegroundColor Yellow
