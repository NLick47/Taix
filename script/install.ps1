#Requires -Version 5.1

[CmdletBinding()]
param(
    [switch]$DesktopShortcut
)

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)

if (-not $isAdmin) {
    try {
        $argList = @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "`"$PSCommandPath`"")
        if ($PSBoundParameters.ContainsKey("DesktopShortcut")) {
            $argList += "-DesktopShortcut"
        }
        Start-Process -FilePath "powershell.exe" -Verb RunAs -ArgumentList $argList
        exit 0
    } catch {
        Write-Host "需要管理员权限才能安装 Taix，但提升请求被取消。" -ForegroundColor Red
        Read-Host "Press Enter to exit"
        exit 1
    }
}

$ErrorActionPreference = "Stop"

$InstallDir = $PSScriptRoot
if (-not $InstallDir) {
    $InstallDir = (Get-Location).Path
}

$Components = @(
    [pscustomobject]@{
        Name       = "Shell"
        ExeName    = "taix-shell.exe"
        TaskName   = "TaixShell"
        InstallVia = "builtin"
    }
)

$requiredExes = @("taix-shell.exe", "taix-monitor-windows.exe", "taix-server.exe", "Taix.exe")
$missing = @()
foreach ($exe in $requiredExes) {
    $p = Join-Path $InstallDir $exe
    if (-not (Test-Path $p)) {
        $missing += $exe
    }
}
if ($missing.Count -gt 0) {
    Write-Host "Error: the following required files are missing:" -ForegroundColor Red
    $missing | ForEach-Object { Write-Host "  - $_" -ForegroundColor Red }
    Write-Host "`nPlease make sure you have extracted the full release package." -ForegroundColor Yellow
    Read-Host "Press Enter to exit"
    exit 1
}

# 覆盖升级时先停掉旧进程，避免旧 shell 继续拉起旧版本
$stopped = @()
foreach ($procName in @("taix-shell", "taix-server", "taix-monitor-windows", "Taix")) {
    $running = Get-Process -Name $procName -ErrorAction SilentlyContinue
    if ($running) {
        $running | Stop-Process -Force -ErrorAction SilentlyContinue
        $stopped += $procName
    }
}
$pluginProcs = Get-Process -Name "taix-plugin-*" -ErrorAction SilentlyContinue
if ($pluginProcs) {
    $pluginProcs | Stop-Process -Force -ErrorAction SilentlyContinue
    $stopped += ($pluginProcs | ForEach-Object { $_.Name } | Select-Object -Unique)
}
if ($stopped.Count -gt 0) {
    Write-Host "[!] Detected running Taix processes: $($stopped -join ', ')" -ForegroundColor Yellow
    Write-Host "[!] They have been stopped. Re-extract the release files now, then run install.ps1 again." -ForegroundColor Yellow
    Read-Host "Press Enter to exit"
    exit 1
}

$clientExe       = Join-Path $InstallDir "Taix.exe"
$StartMenuDir    = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs"
$startMenuSc     = Join-Path $StartMenuDir "Taix.lnk"

$WshShell = New-Object -ComObject WScript.Shell
$sc = $WshShell.CreateShortcut($startMenuSc)
$sc.TargetPath       = $clientExe
$sc.WorkingDirectory = $InstallDir
$sc.Save()
[System.Runtime.Interopservices.Marshal]::ReleaseComObject($WshShell) | Out-Null
Write-Host "[+] Created Start Menu shortcut: $startMenuSc"

if ($DesktopShortcut) {
    $desktopSc = Join-Path $env:USERPROFILE "Desktop\Taix.lnk"
    $WshShell = New-Object -ComObject WScript.Shell
    $sc = $WshShell.CreateShortcut($desktopSc)
    $sc.TargetPath       = $clientExe
    $sc.WorkingDirectory = $InstallDir
    $sc.Save()
    [System.Runtime.Interopservices.Marshal]::ReleaseComObject($WshShell) | Out-Null
    Write-Host "[+] Created Desktop shortcut: $desktopSc"
}

# 插件系统（docs/plugin-plan/07-packaging.md §2.2）：目录兜底 + Toast AUMID 注册
New-Item -ItemType Directory -Force -Path (Join-Path $InstallDir "plugins") | Out-Null
if (Test-Path (Join-Path $InstallDir "webui")) {
    Write-Host "[+] Plugin webui present: webui/ (server hosts http://127.0.0.1:37091/ui/)"
}
try {
    # taix-notify 的 Windows Toast 走此 AppUserModelId（与 taix-notify/src/lib.rs 约定一致）
    $aumid = "Taix.Plugin"
    $aumidKey = "HKCU:\SOFTWARE\Classes\AppUserModelId\$aumid"
    New-Item -Path $aumidKey -Force | Out-Null
    New-ItemProperty -Path $aumidKey -Name "DisplayName" -Value "Taix Plugins" -PropertyType String -Force | Out-Null
    Write-Host "[+] Registered Toast AUMID: $aumid"
} catch {
    Write-Host "[*] Failed to register Toast AUMID: $_" -ForegroundColor Yellow
}


try {
    $defenderPref = Get-MpPreference -ErrorAction SilentlyContinue
    if ($defenderPref) {
        $existingExclusions = $defenderPref.ExclusionPath
        if ($existingExclusions -notcontains $InstallDir) {
            Add-MpPreference -ExclusionPath $InstallDir
            Write-Host "[+] Added Windows Defender exclusion: $InstallDir"
        } else {
            Write-Host "[*] Windows Defender exclusion already exists: $InstallDir"
        }
    } else {
        Write-Host "[*] Windows Defender not available, skipping exclusion" -ForegroundColor Yellow
    }
} catch {
    Write-Host "[*] Failed to add Windows Defender exclusion (requires admin privileges): $_" -ForegroundColor Yellow
}

foreach ($c in $Components) {
    $exePath = Join-Path $InstallDir $c.ExeName

    if ($c.InstallVia -eq "builtin" -and (Test-Path $exePath)) {
        Write-Host "[+] Registering $($c.TaskName) (via builtin install)..."
        $proc = Start-Process -FilePath $exePath -ArgumentList "install" `
            -WorkingDirectory $InstallDir -Wait -PassThru -NoNewWindow
        if ($proc.ExitCode -eq 0) {
            Write-Host "[+] $($c.TaskName) registered successfully"
        } else {
            Write-Host "Warning: $($c.TaskName) install returned exit code $($proc.ExitCode)" -ForegroundColor Yellow
        }
    }
}

$shellExe = Join-Path $InstallDir "taix-shell.exe"
Write-Host "[+] Starting taix-shell..."
Start-Process -FilePath $shellExe -WorkingDirectory $InstallDir

Start-Sleep -Seconds 2

$running = Get-Process -Name "taix-shell" -ErrorAction SilentlyContinue
if ($running) {
    Write-Host "[+] Verified taix-shell is running"
} else {
    Write-Host "Warning: taix-shell does not appear to be running" -ForegroundColor Yellow
}

$LocalAppData = [Environment]::GetFolderPath("LocalApplicationData")
if ([string]::IsNullOrWhiteSpace($LocalAppData)) {
    $LocalAppData = $env:LOCALAPPDATA
}
if (-not [string]::IsNullOrWhiteSpace($LocalAppData)) {
    try {
        $locationFile = Join-Path $LocalAppData "Taix\install-location.txt"
        $locationDir = Split-Path -Parent $locationFile
        New-Item -ItemType Directory -Force -Path $locationDir | Out-Null
        $resolvedInstallDir = (Resolve-Path -LiteralPath $InstallDir).Path
        [System.IO.File]::WriteAllText($locationFile, $resolvedInstallDir, (New-Object System.Text.UTF8Encoding($false)))
        Write-Host "[+] Recorded install location: $locationFile"
    } catch {
        Write-Host "[*] Failed to record install location: $_" -ForegroundColor Yellow
    }
}

Write-Host "`n========================================" -ForegroundColor Green
Write-Host "  Taix installation complete!"            -ForegroundColor Green
Write-Host "========================================" -ForegroundColor Green
Write-Host ""
Write-Host "Install directory: $InstallDir"
Write-Host ""
Write-Host "Auto-launch configuration:"
Write-Host "  - TaixShell  -> Task Scheduler (via taix-shell install)"
Write-Host ""
if (-not $DesktopShortcut) {
    Write-Host "Tip: to also create a Desktop shortcut, run:" -ForegroundColor Cyan
    Write-Host "  .\install.ps1 -DesktopShortcut"               -ForegroundColor Cyan
}
Write-Host ""
Read-Host "Press Enter to exit"
