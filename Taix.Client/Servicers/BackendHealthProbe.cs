using System;
using System.Net;
using System.Net.Http;
using System.Net.NetworkInformation;
using System.Threading;
using System.Threading.Tasks;
using Taix.Client.Servicers.Interfaces;

namespace Taix.Client.Servicers;

public sealed class BackendHealthProbe : IBackendHealthProbe
{
    private static readonly TimeSpan LocalProbeTimeout = TimeSpan.FromMilliseconds(400);
    private static readonly TimeSpan RemoteProbeTimeout = TimeSpan.FromSeconds(6);

    private readonly HttpClient _httpClient;
    private readonly Uri _baseAddress;

    public BackendHealthProbe(HttpClient httpClient)
    {
        _httpClient = httpClient;
        _baseAddress = httpClient.BaseAddress ?? new Uri(ServerEndpoints.DefaultServerUrl);
    }

    public bool IsLocalServerListening()
    {
        if (!_baseAddress.IsLoopback) return false;

        try
        {
            var port = _baseAddress.Port;
            foreach (var endpoint in IPGlobalProperties.GetIPGlobalProperties().GetActiveTcpListeners())
            {
                if (endpoint.Port != port) continue;
                if (IPAddress.IsLoopback(endpoint.Address)
                    || endpoint.Address.Equals(IPAddress.Any)
                    || endpoint.Address.Equals(IPAddress.IPv6Any))
                {
                    return true;
                }
            }
            return false;
        }
        catch
        {
            return true;
        }
    }

    public async Task<bool> CheckAsync(CancellationToken cancellationToken = default)
    {
        var isLocal = _baseAddress.IsLoopback;
        if (isLocal && !IsLocalServerListening()) return false;

        var timeout = isLocal ? LocalProbeTimeout : RemoteProbeTimeout;
        using var timeoutCts = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
        timeoutCts.CancelAfter(timeout);
        try
        {
            using var response = await _httpClient
                .GetAsync("api/health", HttpCompletionOption.ResponseHeadersRead, timeoutCts.Token)
                .ConfigureAwait(false);
            return response.IsSuccessStatusCode;
        }
        catch (OperationCanceledException)
        {
            return false;
        }
        catch (Exception)
        {
            return false;
        }
    }
}
