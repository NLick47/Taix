using System;
using System.Collections.Generic;
using System.IO;
using System.Text.Json;
using Taix.Client.Logging;
using Taix.Client.Servicers.Interfaces;
using Taix.Client.Shared.Models.Config;

namespace Taix.Client.Servicers.Instances;

public class GuideService : IGuideService
{
    private readonly object _gate = new();
    private HashSet<string>? _dismissed;

    private static string CacheFilePath
    {
        get
        {
            if (OperatingSystem.IsMacOS())
            {
                return Path.Combine(
                    Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData),
                    "Taix",
                    "ui.guides.json");
            }

            return Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "ui.guides.json");
        }
    }

    public bool IsDismissed(string guideId)
    {
        if (string.IsNullOrEmpty(guideId)) return true;
        lock (_gate)
        {
            return GetDismissed().Contains(guideId);
        }
    }

    public void MarkDismissed(string guideId)
    {
        if (string.IsNullOrEmpty(guideId)) return;
        lock (_gate)
        {
            var dismissed = GetDismissed();
            if (!dismissed.Add(guideId)) return;
#if !GUIDE_DEBUG
            Save(dismissed);
#endif
        }
    }

    private HashSet<string> GetDismissed()
    {
        if (_dismissed != null) return _dismissed;

        _dismissed = new HashSet<string>(StringComparer.Ordinal);
#if !GUIDE_DEBUG
        try
        {
            if (File.Exists(CacheFilePath))
            {
                var json = File.ReadAllText(CacheFilePath);
                var state = JsonSerializer.Deserialize(json, ClientJsonContext.Default.GuideStateModel);
                if (state?.DismissedGuides != null)
                {
                    foreach (var id in state.DismissedGuides)
                    {
                        if (!string.IsNullOrEmpty(id))
                            _dismissed.Add(id);
                    }
                }
            }
        }
        catch (Exception ex)
        {
            Logger.Warn($"读取引导状态失败: {ex.Message}");
        }
#endif
        return _dismissed;
    }

    private static void Save(HashSet<string> dismissed)
    {
        try
        {
            var directory = Path.GetDirectoryName(CacheFilePath);
            if (!string.IsNullOrEmpty(directory) && !Directory.Exists(directory))
                Directory.CreateDirectory(directory);

            var state = new GuideStateModel { DismissedGuides = new List<string>(dismissed) };
            var json = JsonSerializer.Serialize(state, ClientJsonContext.Default.GuideStateModel);
            var tempPath = CacheFilePath + ".tmp";
            File.WriteAllText(tempPath, json);
            File.Move(tempPath, CacheFilePath, overwrite: true);
        }
        catch (Exception ex)
        {
            Logger.Warn($"保存引导状态失败: {ex.Message}");
        }
    }
}
