using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using Taix.Client.Logging;
using Taix.Client.Platform;
using Taix.Client.Servicers.Interfaces;

namespace Taix.Client.Servicers;

public sealed class LocalBackendLauncher : ILocalBackendLauncher
{
    public bool IsRunning()
    {
        Process[] processes;
        try
        {
            processes = Process.GetProcessesByName("taix-shell");
        }
        catch
        {
            return false;
        }

        var found = false;
        foreach (var process in processes)
        {
            using (process)
            {
                try
                {
                    if (process.HasExited) continue;
                    if (OperatingSystem.IsMacOS())
                    {
                        string? path = null;
                        try
                        {
                            path = process.MainModule?.FileName;
                        }
                        catch
                        {
                        }
                        var expected = Path.Combine(PlatformPaths.MacToolsDirectory, "taix-shell");
                        if (!string.IsNullOrEmpty(path) && !string.Equals(path, expected, StringComparison.Ordinal))
                        {
                            continue;
                        }
                    }
                    found = true;
                }
                catch
                {
                    found = true;
                }
            }
            if (found) break;
        }
        return found;
    }

    public bool TryLaunch()
    {
        if (!string.Equals(ServerEndpoints.ServerUrl, ServerEndpoints.DefaultServerUrl, StringComparison.Ordinal))
        {
            Logger.Info("[LocalBackend] 未使用默认服务端地址，跳过拉起本地后台");
            return false;
        }

        var launch = ResolveLaunchSpec();
        if (launch == null)
        {
            Logger.Info("[LocalBackend] 未找到本地 taix-shell，跳过自动拉起");
            return false;
        }

        return TryStart(launch);
    }

    private static LaunchSpec? ResolveLaunchSpec()
    {
        if (OperatingSystem.IsWindows())
        {
            var exePath = Path.Combine(AppContext.BaseDirectory, "taix-shell.exe");
            if (!File.Exists(exePath)) return null;
            return new LaunchSpec(
                exePath,
                AppContext.BaseDirectory,
                Array.Empty<string>(),
                new Dictionary<string, string?>());
        }

        if (OperatingSystem.IsMacOS())
        {
            // 仅在 .app 包内运行时生效，避免开发目录误拉起机器上已安装的 TaixTools
            if (!AppContext.BaseDirectory.Contains(".app/Contents/MacOS", StringComparison.Ordinal))
            {
                return null;
            }

            var toolsDir = PlatformPaths.MacToolsDirectory;
            var exePath = Path.Combine(toolsDir, "taix-shell");
            if (!File.Exists(exePath)) return null;
            return new LaunchSpec(
                exePath,
                toolsDir,
                new[] { "run" },
                new Dictionary<string, string?> { ["TAIX_EXE_DIR"] = toolsDir });
        }

        return null;
    }

    private static bool TryStart(LaunchSpec spec)
    {
        try
        {
            var startInfo = new ProcessStartInfo
            {
                FileName = spec.FileName,
                WorkingDirectory = spec.WorkingDirectory,
                UseShellExecute = false,
                CreateNoWindow = true,
            };
            foreach (var argument in spec.Arguments)
            {
                startInfo.ArgumentList.Add(argument);
            }
            foreach (var (key, value) in spec.Environment)
            {
                startInfo.Environment[key] = value;
            }

            using var process = Process.Start(startInfo);
            if (process == null)
            {
                Logger.Warn($"[LocalBackend] 无法启动本地后台：{spec.FileName}");
                return false;
            }

            Logger.Info($"[LocalBackend] 已拉起本地后台：{spec.FileName} (pid={process.Id})");
            return true;
        }
        catch (Exception ex)
        {
            Logger.Warn($"[LocalBackend] 拉起本地后台失败：{ex.Message}");
            return false;
        }
    }

    private sealed record LaunchSpec(
        string FileName,
        string WorkingDirectory,
        IReadOnlyList<string> Arguments,
        IReadOnlyDictionary<string, string?> Environment);
}
