using System;
using Taix.Client.Models;

namespace Taix.Client.Servicers.Interfaces;

public interface IBackendConnectionService : IDisposable
{
    ConnectionStatus Status { get; }

    event EventHandler<BackendConnectionChangedEventArgs>? StatusChanged;

    void Start();
}
