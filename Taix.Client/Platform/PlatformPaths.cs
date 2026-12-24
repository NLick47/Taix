using System;
using System.IO;

namespace Taix.Client.Platform;

public static class PlatformPaths
{
    public const string MacToolsDirectory = "/Applications/TaixTools";

    public static string MacLogsDirectory => Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.UserProfile),
        "Library",
        "Logs",
        "Taix");
}
