#Requires -Version 5.1

[CmdletBinding()]
param()

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)

if (-not $isAdmin) {
    try {
        Start-Process -FilePath "powershell.exe" `
            -Verb RunAs `
            -ArgumentList "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "`"$PSCommandPath`""
        exit 0
    } catch {
        Write-Host "需要管理员权限才能卸载 Taix，但提升请求被取消。" -ForegroundColor Red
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

function Unregister-TaskSchedulerJob {
    param([string]$TaskName)
    $proc = Start-Process -FilePath "schtasks.exe" `
        -ArgumentList "/DELETE","/F","/TN","`"$TaskName`"" `
        -Wait -PassThru -NoNewWindow
    return ($proc.ExitCode -eq 0)
}

$WshShell     = New-Object -ComObject WScript.Shell
$StartMenuDir = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs"
$StartupDir   = $WshShell.SpecialFolders("Startup")
[System.Runtime.Interopservices.Marshal]::ReleaseComObject($WshShell) | Out-Null

$shortcuts = @(
    (Join-Path $StartMenuDir "Taix.lnk"),
    (Join-Path $env:USERPROFILE "Desktop\Taix.lnk")
)

foreach ($sc in $shortcuts) {
    if (Test-Path $sc) {
        try {
            Remove-Item $sc -Force -ErrorAction Stop
            Write-Host "[+] Removed: $sc"
        } catch {
            Write-Host "[-] Could not remove: $sc (locked by another process)" -ForegroundColor Yellow
        }
    }
}

$processNames = @("taix-shell", "taix-server", "taix-monitor-windows", "Taix")
foreach ($procName in $processNames) {
    $running = Get-Process -Name $procName -ErrorAction SilentlyContinue
    if ($running) {
        $running | Stop-Process -Force -ErrorAction SilentlyContinue
        Write-Host "[+] Stopped process: $procName"
    }
}

# 插件进程（taix-plugin-<id>.exe，SDK 侧永不自杀，必须显式杀掉）
$pluginProcs = Get-Process -Name "taix-plugin-*" -ErrorAction SilentlyContinue
if ($pluginProcs) {
    $pluginProcs | Stop-Process -Force -ErrorAction SilentlyContinue
    Write-Host "[+] Stopped plugin processes: $(($pluginProcs | ForEach-Object { $_.Name } | Select-Object -Unique) -join ', ')"
}

Start-Sleep -Seconds 1

foreach ($c in $Components) {
    $exePath = Join-Path $InstallDir $c.ExeName

    if ($c.InstallVia -eq "builtin" -and (Test-Path $exePath)) {
        Write-Host "[+] Unregistering $($c.TaskName) (via builtin uninstall)..."
        $proc = Start-Process -FilePath $exePath -ArgumentList "uninstall" `
            -Wait -PassThru -NoNewWindow
        if ($proc.ExitCode -eq 0) {
            Write-Host "[+] $($c.TaskName) unregistered"
        } else {
            Write-Host "Warning: $($c.TaskName) uninstall returned exit code $($proc.ExitCode)" -ForegroundColor Yellow
        }
    } else {
        Write-Host "[+] Unregistering $($c.TaskName) from Task Scheduler..."
        if (Unregister-TaskSchedulerJob -TaskName $c.TaskName) {
            Write-Host "[+] $($c.TaskName) unregistered"
        } else {
            Write-Host "Warning: could not unregister $($c.TaskName) (may not exist)" -ForegroundColor Yellow
        }
    }
}

$legacyTasks = @("TaixMonitor", "TaixServer")
foreach ($task in $legacyTasks) {
    $proc = Start-Process -FilePath "schtasks.exe" `
        -ArgumentList "/DELETE","/F","/TN","`"$task`"" `
        -Wait -PassThru -NoNewWindow -ErrorAction SilentlyContinue
    if ($proc.ExitCode -eq 0) {
        Write-Host "[+] Cleaned legacy task: $task"
    }
}

$regPath = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
$oldKeys = @("Taix", "TaixServer", "TaixMonitor", "TaixShell")
foreach ($key in $oldKeys) {
    $prop = Get-ItemProperty -Path $regPath -Name $key -ErrorAction SilentlyContinue
    if ($prop) {
        Remove-ItemProperty -Path $regPath -Name $key -Force
        Write-Host "[+] Cleaned legacy registry entry: $key"
    }
}

$exeFiles = @(
    (Join-Path $InstallDir "Taix.exe"),
    (Join-Path $InstallDir "taix-shell.exe"),
    (Join-Path $InstallDir "taix-server.exe"),
    (Join-Path $InstallDir "taix-monitor-windows.exe")
)

foreach ($exe in $exeFiles) {
    if (Test-Path $exe) {
        try {
            Remove-Item $exe -Force -ErrorAction Stop
            Write-Host "[+] Removed executable: $exe"
        } catch {
            Write-Host "[-] Could not remove: $exe (locked by another process)" -ForegroundColor Yellow
        }
    }
}

# 插件目录与 webui 静态资源：随主程序一起清掉，避免残留被下次安装直接复用
foreach ($dirName in @("plugins", "webui")) {
    $dirPath = Join-Path $InstallDir $dirName
    if (Test-Path $dirPath) {
        try {
            Remove-Item $dirPath -Recurse -Force -ErrorAction Stop
            Write-Host "[+] Removed directory: $dirPath"
        } catch {
            Write-Host "[-] Could not remove: $dirPath (locked by another process)" -ForegroundColor Yellow
        }
    }
}
$bundledMarker = Join-Path $InstallDir ".taix-installer-plugins"
if (Test-Path $bundledMarker) {
    try {
        Remove-Item $bundledMarker -Force -ErrorAction Stop
        Write-Host "[+] Removed file: $bundledMarker"
    } catch {
        Write-Host "[-] Could not remove: $bundledMarker ($_)" -ForegroundColor Yellow
    }
}

# 插件系统：Toast 通知身份注册表项
# install.ps1 只注册共享的 Taix.Plugin；插件运行时还会按自己的 id 建
# Taix.Plugin.<id>（taix-notify/src/lib.rs），这里按前缀一并清掉
$AumidRoot = "HKCU:\SOFTWARE\Classes\AppUserModelId"
if (Test-Path $AumidRoot) {
    $pluginAumids = @(Get-ChildItem -Path $AumidRoot -ErrorAction SilentlyContinue |
        Where-Object { $_.PSChildName -eq "Taix.Plugin" -or $_.PSChildName -like "Taix.Plugin.*" })
    foreach ($key in $pluginAumids) {
        try {
            Remove-Item -Path $key.PSPath -Recurse -Force -ErrorAction Stop
            Write-Host "[+] Unregistered Toast AUMID: $($key.PSChildName)"
        } catch {
            Write-Host "[-] Could not unregister Toast AUMID: $($key.PSChildName) ($_)" -ForegroundColor Yellow
        }
    }
}

# 通知图标与 AUMID 成对落盘（%LOCALAPPDATA%\Taix\plugin-icons），一并清掉；
# 首次发通知时会自动重新生成
$pluginIconDir = Join-Path $env:LOCALAPPDATA "Taix\plugin-icons"
if (Test-Path $pluginIconDir) {
    try {
        Remove-Item $pluginIconDir -Recurse -Force -ErrorAction Stop
        Write-Host "[+] Removed directory: $pluginIconDir"
    } catch {
        Write-Host "[-] Could not remove: $pluginIconDir (locked by another process)" -ForegroundColor Yellow
    }
}

$LocalAppData = [Environment]::GetFolderPath("LocalApplicationData")
if ([string]::IsNullOrWhiteSpace($LocalAppData)) {
    $LocalAppData = $env:LOCALAPPDATA
}
if (-not [string]::IsNullOrWhiteSpace($LocalAppData)) {
    $locationFile = Join-Path $LocalAppData "Taix\install-location.txt"
    if (Test-Path -LiteralPath $locationFile) {
        try {
            $recorded = [System.IO.File]::ReadAllText($locationFile).Trim()
            $resolvedInstallDir = (Resolve-Path -LiteralPath $InstallDir).Path
            $sameInstall = (-not [string]::IsNullOrWhiteSpace($recorded)) -and ($recorded -ieq $resolvedInstallDir)
            if (-not $sameInstall -and -not [string]::IsNullOrWhiteSpace($recorded)) {
                try {
                    $recordedResolved = (Resolve-Path -LiteralPath $recorded -ErrorAction Stop).Path
                    $sameInstall = $recordedResolved -ieq $resolvedInstallDir
                } catch {
                }
            }
            if ($sameInstall) {
                Remove-Item -LiteralPath $locationFile -Force -ErrorAction Stop
                Write-Host "[+] Removed install location record: $locationFile"
                $locationDir = Split-Path -Parent $locationFile
                if ((Test-Path -LiteralPath $locationDir) -and -not (Get-ChildItem -LiteralPath $locationDir -Force -ErrorAction SilentlyContinue)) {
                    Remove-Item -LiteralPath $locationDir -Force -ErrorAction SilentlyContinue
                }
            }
        } catch {
            Write-Host "[-] Could not clean install location record: $_" -ForegroundColor Yellow
        }
    }
}

Write-Host "`n========================================" -ForegroundColor Green
Write-Host "  Taix uninstallation complete!"          -ForegroundColor Green
Write-Host "========================================" -ForegroundColor Green
Write-Host ""
Write-Host "Note: executables have been removed, but user data"
Write-Host "(configs, databases, logs, etc.) were preserved."
Write-Host ""
Read-Host "Press Enter to exit"
