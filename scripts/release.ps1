#Requires -Version 5.1
<#
.SYNOPSIS
  构建并打包 PAgent 的 Windows x64 发布包。

.DESCRIPTION
  步骤：
    1. 构建前端（npm --prefix web run build），并检查 web\dist\index.html；
    2. cargo build --release -p pagent；
    3. 把 target\release\pagent.exe 与 README.md 打包成
       dist\pagent-v<ver>-windows-x64.zip（zip 内路径统一使用正斜杠）；
    4. 重新生成 dist\SHA256SUMS.txt（覆盖 dist 下所有平台的发布产物）；
    5. 指定 -Publish 时调用 gh 发布：release 已存在则 upload --clobber，
       否则 release create。

.PARAMETER Publish
  打包后通过 GitHub CLI（gh）发布到当前仓库的 GitHub Release。

.PARAMETER SkipTests
  跳过发布前的 cargo test / npm test（默认会运行）。

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File scripts\release.ps1

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File scripts\release.ps1 -Publish
#>
[CmdletBinding()]
param(
    [switch]$Publish,
    [switch]$SkipTests
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Write-Step {
    param([string]$Message)
    Write-Host "==> $Message" -ForegroundColor Cyan
}

function Invoke-Native {
    param(
        [string]$Label,
        [scriptblock]$Command
    )
    & $Command
    if ($LASTEXITCODE -ne 0) {
        throw "$Label 失败（退出码 $LASTEXITCODE）"
    }
}

function Get-ReleaseVersion {
    param([string]$CargoTomlPath)
    $text = Get-Content -LiteralPath $CargoTomlPath -Raw -Encoding UTF8
    if ($text -notmatch '(?ms)^\[workspace\.package\]\s*.*?^version\s*=\s*"([^"]+)"') {
        throw "无法从 $CargoTomlPath 读取 [workspace.package] 的版本号"
    }
    return $Matches[1]
}

function Update-Checksums {
    param([string]$DistDir)
    $files = @(Get-ChildItem -LiteralPath $DistDir -File |
        Where-Object { $_.Name -match '^pagent-v.+-(windows-x64\.zip|macos-arm64\.tar\.gz)$' } |
        Sort-Object Name)
    if ($files.Count -eq 0) {
        throw "dist 目录里没有找到可校验的发布产物：$DistDir"
    }
    $lines = foreach ($file in $files) {
        $hash = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
        "$hash  $($file.Name)"
    }
    $out = Join-Path $DistDir 'SHA256SUMS.txt'
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($out, (($lines -join "`n") + "`n"), $utf8NoBom)
    return @{ Path = $out; Lines = $lines }
}

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Set-Location -LiteralPath $repoRoot

# cargo 通常安装在 %USERPROFILE%\.cargo\bin；若当前终端的 PATH 还没包含它则临时补上。
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    $cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
    if (Test-Path -LiteralPath (Join-Path $cargoBin 'cargo.exe') -PathType Leaf) {
        $env:Path = "$cargoBin;$env:Path"
    }
    else {
        throw '未找到 cargo：请先安装 Rust（https://rustup.rs），或把 %USERPROFILE%\.cargo\bin 加入 PATH'
    }
}

$version = Get-ReleaseVersion -CargoTomlPath (Join-Path $repoRoot 'Cargo.toml')
$artifactName = "pagent-v$version-windows-x64.zip"
$distDir = Join-Path $repoRoot 'dist'
$artifactPath = Join-Path $distDir $artifactName
$indexHtml = Join-Path $repoRoot 'web\dist\index.html'
$exePath = Join-Path $repoRoot 'target\release\pagent.exe'
$readmePath = Join-Path $repoRoot 'README.md'

Write-Host "PAgent 版本：$version"

# 1. 前端（必须在 cargo build 之前完成，前端产物通过 rust-embed 编进二进制）
Write-Step '构建前端（npm --prefix web run build）'
Invoke-Native '构建前端' { npm --prefix web run build }

if (-not (Test-Path -LiteralPath $indexHtml -PathType Leaf)) {
    throw "缺少 $indexHtml：前端构建没有产出 index.html，无法继续打包"
}
$indexContent = Get-Content -LiteralPath $indexHtml -Raw -Encoding UTF8
if ($indexContent -notmatch 'assets/' -or $indexContent -notmatch '<div id="app"') {
    throw "$indexHtml 看起来不是有效的 Vite 构建产物（缺少 assets/ 或 #app）"
}
Write-Host "    前端入口：$indexHtml"

if (-not $SkipTests) {
    Write-Step '运行测试（cargo test --workspace）'
    Invoke-Native 'cargo test --workspace' { cargo test --workspace --quiet }
    Write-Step '运行前端测试（npm --prefix web test）'
    Invoke-Native '前端测试' { npm --prefix web test }
}

# 2. Release 构建
Write-Step '编译 Windows x64 release 版本（cargo build --release -p pagent）'
Invoke-Native 'cargo build --release' { cargo build --release -p pagent }

if (-not (Test-Path -LiteralPath $exePath -PathType Leaf)) {
    throw "缺少 $exePath：release 构建没有产出 pagent.exe"
}
if (-not (Test-Path -LiteralPath $readmePath -PathType Leaf)) {
    throw "缺少 $readmePath"
}

# 3. 打包 zip（二进制 + README.md，使用 .NET ZipArchive，避免 Compress-Archive 在
#    PowerShell 5.1 下写入反斜杠路径）
Write-Step "打包 dist\$artifactName"
New-Item -ItemType Directory -Force -Path $distDir | Out-Null
if (Test-Path -LiteralPath $artifactPath) {
    Remove-Item -LiteralPath $artifactPath -Force
}

Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem

$zip = [System.IO.Compression.ZipFile]::Open($artifactPath, [System.IO.Compression.ZipArchiveMode]::Create)
try {
    [void][System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
        $zip, $exePath, 'pagent.exe', [System.IO.Compression.CompressionLevel]::Optimal)
    [void][System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
        $zip, $readmePath, 'README.md', [System.IO.Compression.CompressionLevel]::Optimal)
}
finally {
    $zip.Dispose()
}

# 4. 校验和
Write-Step '生成 dist\SHA256SUMS.txt'
$checksums = Update-Checksums -DistDir $distDir
foreach ($line in $checksums.Lines) {
    Write-Host "    $line"
}

# 5. 发布（可选）
if ($Publish) {
    $tag = "v$version"
    Write-Step "发布到 GitHub Release $tag（gh）"
    if (-not (Get-Command gh -ErrorAction SilentlyContinue)) {
        throw '未找到可用的 gh（GitHub CLI），无法发布'
    }

    $exists = $false
    & gh release view $tag *> $null
    if ($LASTEXITCODE -eq 0) {
        $exists = $true
    }

    if ($exists) {
        Write-Host "    release $tag 已存在，上传并覆盖 $artifactName"
        Invoke-Native '上传 release 产物' { gh release upload $tag $artifactPath --clobber }
    }
    else {
        Write-Host "    创建 release $tag"
        Invoke-Native '创建 GitHub Release' { gh release create $tag $artifactPath --title "PAgent $tag" --generate-notes }
    }
}

Write-Host ''
Write-Host '完成。产物：' -ForegroundColor Green
Write-Host "  $artifactPath"
Write-Host "  $($checksums.Path)"
