using System;
using System.Diagnostics;
using System.Threading;
using System.Threading.Tasks;
using Taix.Client.Logging;
using Taix.Client.Servicers.Interfaces;

namespace Taix.Client.Servicers;

public sealed class LocalBackendStartupService : ILocalBackendStartupService
{
    private static readonly TimeSpan StartupTimeout = TimeSpan.FromSeconds(5);
    private static readonly TimeSpan PollInterval = TimeSpan.FromMilliseconds(150);
    private static readonly TimeSpan PreLaunchGracePeriod = TimeSpan.FromMilliseconds(200);

    private readonly IBackendHealthProbe _healthProbe;
    private readonly ILocalBackendLauncher _launcher;
    private int _attempted;

    public LocalBackendStartupService(IBackendHealthProbe healthProbe, ILocalBackendLauncher launcher)
    {
        _healthProbe = healthProbe;
        _launcher = launcher;
    }

    public async Task<bool> EnsureReadyAsync(CancellationToken cancellationToken = default)
    {
        if (cancellationToken.IsCancellationRequested) return false;

        if (!string.Equals(ServerEndpoints.ServerUrl, ServerEndpoints.DefaultServerUrl, StringComparison.Ordinal))
        {
            Logger.Info("[LocalBackend] 未使用默认服务端地址，跳过自动拉起本地后台");
            return await _healthProbe.CheckAsync(cancellationToken).ConfigureAwait(false);
        }

        if (Interlocked.Exchange(ref _attempted, 1) != 0)
        {
            return await _healthProbe.CheckAsync(cancellationToken).ConfigureAwait(false);
        }

        var startedAt = Stopwatch.StartNew();
        using var deadlineCts = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
        deadlineCts.CancelAfter(StartupTimeout);
        var token = deadlineCts.Token;

        if (await _healthProbe.CheckAsync(token).ConfigureAwait(false))
        {
            Logger.Info($"[LocalBackend] 本地后台服务已在运行（{startedAt.ElapsedMilliseconds} ms）");
            return true;
        }

        if (!_healthProbe.IsLocalServerListening())
        {
            if (_launcher.IsRunning())
            {
                Logger.Info("[LocalBackend] 检测到 taix-shell 已在运行，等待本地后台就绪");
            }
            else
            {
                try
                {
                    await Task.Delay(PreLaunchGracePeriod, token).ConfigureAwait(false);
                }
                catch (OperationCanceledException)
                {
                }

                if (token.IsCancellationRequested) return false;

                if (await _healthProbe.CheckAsync(token).ConfigureAwait(false))
                {
                    Logger.Info($"[LocalBackend] 本地后台服务已就绪（{startedAt.ElapsedMilliseconds} ms）");
                    return true;
                }

                if (_launcher.IsRunning())
                {
                    Logger.Info("[LocalBackend] 检测到 taix-shell 已在运行，跳过重复拉起");
                }
                else
                {
                    Logger.Info("[LocalBackend] 本地服务端口未监听，开始拉起 taix-shell");
                    if (!_launcher.TryLaunch())
                    {
                        return false;
                    }
                }
            }
        }
        else
        {
            Logger.Info("[LocalBackend] 本地服务端口已监听但健康检查未通过，确保 taix-shell 已启动");
            if (!_launcher.IsRunning() && !_launcher.TryLaunch())
            {
                return false;
            }
        }

        while (!token.IsCancellationRequested && startedAt.Elapsed < StartupTimeout)
        {
            var remaining = StartupTimeout - startedAt.Elapsed;
            if (remaining <= TimeSpan.Zero) break;

            try
            {
                await Task.Delay(remaining < PollInterval ? remaining : PollInterval, token).ConfigureAwait(false);
            }
            catch (OperationCanceledException)
            {
                break;
            }

            if (await _healthProbe.CheckAsync(token).ConfigureAwait(false))
            {
                Logger.Info($"[LocalBackend] 本地后台服务已就绪（{startedAt.ElapsedMilliseconds} ms）");
                return true;
            }
        }

        Logger.Warn($"[LocalBackend] 本地后台服务未在 {StartupTimeout.TotalSeconds:0}s 内就绪（已等待 {startedAt.ElapsedMilliseconds} ms）");
        return false;
    }
}
