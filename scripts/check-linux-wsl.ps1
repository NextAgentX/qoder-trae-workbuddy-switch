<#
.SYNOPSIS
  在 Windows 上经 WSL2 Ubuntu 一键执行 Linux 真实编译 / 运行验证。

.DESCRIPTION
  Windows 原生 `cargo check --target x86_64-unknown-linux-gnu` 在 server / core dev-deps
  上会被 `buddy-switch-vault` 的 vendored OpenSSL build script 卡住（缺真实 perl/make，
  且 `scripts/cross-cc-stub.rs` 只适用于无 OpenSSL 的包）。本脚本把验证放进本机 WSL2
  Linux 发行版，实际用 Linux 的 rustc/gcc 编译并运行 Unix 专有测试：

    1. `cargo check -p buddy-switch-gateway --all-targets --locked`（含 #[cfg(unix)] 测试）
    2. `cargo test -p buddy-switch-gateway --lib --locked kill_process_tree ...`（进程组 killpg 实测）
    3. `cargo test -p buddy-switch-gateway --lib --locked attach_ready_log ...`（WB Ready 日志 / socket 字节单测）
    4. `cargo check -p buddy-switch-core --lib --locked`

  脚本本体在 `scripts/check-linux-wsl.sh`（Ubuntu CI 也直接调用同一份，避免本地与 CI 漂移）。
  若 WSL 里没有 Rust，可先安装 rustup；本机已验证 Ubuntu 自带 rustc 1.100.1 可用。

.PARAMETER Distro
  WSL 发行版名，默认 `Ubuntu`（`wsl.exe -l -v` 可查看）。

.PARAMETER RepoPath
  仓库根目录，默认取本脚本上一级目录。

.PARAMETER SkipReadyTests
  跳过 `attach_ready_log` 单测（设 WB_LINUX_SKIP_READY_TESTS=1）。

.EXAMPLE
  pwsh -NoProfile -File scripts/check-linux-wsl.ps1
  pwsh -NoProfile -File scripts/check-linux-wsl.ps1 -Distro Ubuntu -SkipReadyTests
#>
[CmdletBinding()]
param(
  [string]$Distro = "Ubuntu",
  [string]$RepoPath = (Split-Path -Parent $PSScriptRoot),
  [switch]$SkipReadyTests
)

$ErrorActionPreference = "Stop"

if (-not (Get-Command wsl.exe -ErrorAction SilentlyContinue)) {
  throw "找不到 wsl.exe：请确认 Windows 已安装并启用 WSL2。"
}

# 确认发行版可用（直接跑 true，避免解析 `wsl -l -q` 的 UTF-16 / 本地化输出）。
& wsl.exe -d $Distro -- true *> $null
if ($LASTEXITCODE -ne 0) {
  $list = (& wsl.exe -l -v 2>&1 | Out-String).Trim()
  throw "WSL 发行版 `"$Distro`" 不可用。当前 WSL 列表：`n$list`n可用 -Distro 指定。"
}

$repo = (Resolve-Path -LiteralPath $RepoPath).Path.TrimEnd('\')
$linuxRepo = $null
try {
  # wsl.exe 的 argv 传递会吞掉反斜杠，先转成正斜杠再交给 wslpath。
  $winForward = $repo -replace '\\', '/'
  $linuxRepo = (& wsl.exe -d $Distro -- wslpath -a "$winForward" 2>$null | Out-String).Trim()
} catch {
  $linuxRepo = $null
}
if ([string]::IsNullOrWhiteSpace($linuxRepo) -or $linuxRepo -notmatch '^/') {
  # 退化映射：D:\a\b -> /mnt/d/a/b
  if ($repo -match '^([A-Za-z]):\\(.*)$') {
    $drive = $Matches[1].ToLowerInvariant()
    $rest = $Matches[2] -replace '\\', '/'
    $linuxRepo = "/mnt/$drive/$rest"
  } else {
    throw "无法把 Windows 路径转换为 WSL 路径：$repo"
  }
}

Write-Host "WSL distro : $Distro"
Write-Host "repo (win) : $repo"
Write-Host "repo (wsl) : $linuxRepo"
if ($SkipReadyTests) {
  Write-Host "SkipReady  : 是（WB_LINUX_SKIP_READY_TESTS=1）"
}
Write-Host ""

# 使用 bash -lc 让登录 shell 注入 cargo 环境；转义仓库路径中的单引号。
$escaped = $linuxRepo.Replace("'", "'\''")
$envPrefix = if ($SkipReadyTests) { "WB_LINUX_SKIP_READY_TESTS=1 " } else { "" }
$cmd = "cd '$escaped' && ${envPrefix}bash scripts/check-linux-wsl.sh"

& wsl.exe -d $Distro -- bash -lc $cmd
$code = $LASTEXITCODE
if ($code -ne 0) {
  Write-Error "WSL Linux 验证失败（退出码 $code）。请查看上方输出；若为缺少 Rust 工具链，请在 $Distro 内安装 rustup。"
  exit $code
}
Write-Host "WSL Linux 验证通过。" -ForegroundColor Green
exit 0