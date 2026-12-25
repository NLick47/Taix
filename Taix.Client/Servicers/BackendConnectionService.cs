using System;
using System.Threading;
using System.Threading.Tasks;
using Taix.Client.Logging;
using Taix.Client.Models;
using Taix.Client.Servicers.Interfaces;

namespace Taix.Client.Servicers;

public sealed class BackendConnectionService : IBackendConnectionService
{
    private static readonly TimeSpan MonitorInterval = TimeSpan.FromSeconds(5);

    private readonly ILocalBackendStartupService _startupService;
    private readonly IBackendHealthProbe _healthProbe;
    private readonly CancellationTokenSource _cts = new();
    private int _started;
    private int _disposed;
    private ConnectionStatus _status = ConnectionStatus.Checking;

    public BackendConnectionService(
        ILocalBackendStartupService startupService,
        IBackendHealthProbe healthProbe)
    {
        _startupService = startupService;
        _healthProbe = healthProbe;
    }

    public ConnectionStatus Status => _status;

    public event EventHandler<BackendConnectionChangedEventArgs>? StatusChanged;

    public void Start()
    {
        if (Interlocked.Exchange(ref _started, 1) != 0) return;
        var token = _cts.Token;
        _ = Task.Run(() => RunAsync(token));
    }

    private async Task RunAsync(CancellationToken cancellationToken)
    {
        try
        {
            var ready = await _startupService.EnsureReadyAsync(cancellationToken).ConfigureAwait(false);
            if (cancellationToken.IsCancellationRequested) return;
            SetStatus(ready ? ConnectionStatus.Connected : ConnectionStatus.Disconnected);

            while (!cancellationToken.IsCancellationRequested)
            {
                await Task.Delay(MonitorInterval, cancellationToken).ConfigureAwait(false);
                var healthy = await _healthProbe.CheckAsync(cancellationToken).ConfigureAwait(false);
                if (cancellationToken.IsCancellationRequested) return;
                SetStatus(healthy ? ConnectionStatus.Connected : ConnectionStatus.Disconnected);
            }
        }
        catch (OperationCanceledException)
        {
        }
        catch (Exception ex)
        {
            Logger.Error($"后台连接监控异常: {ex.Message}", ex);
        }
    }

    private void SetStatus(ConnectionStatus next)
    {
        var previous = _status;
        if (previous == next) return;
        _status = next;
        StatusChanged?.Invoke(this, new BackendConnectionChangedEventArgs(previous, next));
    }

    public void Dispose()
    {
        if (Interlocked.Exchange(ref _disposed, 1) != 0) return;
        _cts.Cancel();
        _cts.Dispose();
    }
}
