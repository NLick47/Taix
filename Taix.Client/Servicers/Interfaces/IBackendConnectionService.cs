using System;
using System.Threading;
using System.Threading.Tasks;
using Taix.Client.Models;

namespace Taix.Client.Servicers.Interfaces;

public interface IBackendConnectionService : IDisposable
{
    ConnectionStatus Status { get; }

    event EventHandler<BackendConnectionChangedEventArgs>? StatusChanged;

    void Start();

    Task<ConnectionStatus> WaitForInitialCheckAsync(CancellationToken cancellationToken = default);
}
