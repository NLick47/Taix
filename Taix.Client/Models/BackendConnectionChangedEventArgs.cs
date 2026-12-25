using System;

namespace Taix.Client.Models;

public sealed class BackendConnectionChangedEventArgs : EventArgs
{
    public BackendConnectionChangedEventArgs(ConnectionStatus previous, ConnectionStatus current)
    {
        Previous = previous;
        Current = current;
    }

    public ConnectionStatus Previous { get; }

    public ConnectionStatus Current { get; }
}
