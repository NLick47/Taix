using System.Threading;
using System.Threading.Tasks;

namespace Taix.Client.Servicers.Interfaces;

public interface IBackendHealthProbe
{
    bool IsLocalServerListening();

    Task<bool> CheckAsync(CancellationToken cancellationToken = default);
}
