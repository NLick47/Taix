using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Threading;
using System.Threading.Tasks;
using Taix.Client.Librarys.Api;
using Taix.Client.Logging;
using Taix.Client.Platform;
using Taix.Client.Servicers.Interfaces;

namespace Taix.Client.Servicers;

/// <summary>
/// 客户端启动时按需拉起本地 taix-shell（Windows 同目录 taix-shell.exe；
/// macOS /Applications/TaixTools/taix-shell），不负责注册开机自启。
/// </summary>
public sealed class LocalBackendLauncher : ILocalBackendLauncher
{
    private static readonly TimeSpan StartupTimeout = TimeSpan.FromSeconds(5);
    private static readonly TimeSpan PollInterval = TimeSpan.FromMilliseconds(150);

    private readonly ITaixApiClient _apiClient;
    private int _launchAttempted;

    public LocalBackendLauncher(ITaixApiClient apiClient)
    {
        _apiClient = apiClient;
    }

    public async Task<bool> EnsureStartedAsync(CancellationToken cancellationToken = default)
    {
        if (await _apiClient.HealthCheckAsync())
        {
            return true;
        }

        // 已通过 TAIX_SERVER 指向其他服务端或自定义端口时不拉起本地后台
        if (!string.Equals(ServerEndpoints.ServerUrl, ServerEndpoints.DefaultServerUrl, StringComparison.Ordinal))
        {
            Logger.Info("[LocalBackend] 未使用默认服务端地址，跳过自动拉起本地后台");
            return false;
        }

        if (Interlocked.Exchange(ref _launchAttempted, 1) != 0)
        {
            return false;
        }

        var launch = ResolveLaunchSpec();
        if (launch == null)
        {
            Logger.Info("[LocalBackend] 未找到本地 taix-shell，跳过自动拉起");
            return false;
        }

        if (!TryLaunch(launch))
        {
            return false;
        }

        var deadline = DateTime.UtcNow + StartupTimeout;
        while (DateTime.UtcNow < deadline)
        {
            try
            {
                await Task.Delay(PollInterval, cancellationToken);
            }
            catch (OperationCanceledException)
            {
                return false;
            }

            if (await _apiClient.HealthCheckAsync())
            {
                Logger.Info("[LocalBackend] 本地后台服务已就绪");
                return true;
            }
        }

        Logger.Warn($"[LocalBackend] 已拉起 {launch.FileName}，但等待服务就绪超时（{StartupTimeout.TotalSeconds:0}s）");
        return false;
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

    private static bool TryLaunch(LaunchSpec spec)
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

            Logger.Info($"[LocalBackend] 已拉起本地后台：{spec.FileName}");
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
