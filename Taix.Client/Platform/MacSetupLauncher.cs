using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;

namespace Taix.Client.Platform;

/// <summary>macOS 首次启动与版本更新时启动内嵌的 TaixSetup.app 设置助手。</summary>
public static class MacSetupLauncher
{
    private const string SetupVersionFileName = "SetupVersion.txt";
    private const string ToolsDirectory = PlatformPaths.MacToolsDirectory;
    private static readonly string[] RequiredTools = { "taix-shell", "taix-server", "taix-monitor-macos" };

    /// <returns>true 表示已交由设置助手处理，客户端应直接退出。</returns>
    public static bool TryHandleFirstRun(string[]? args)
    {
        if (!RuntimeInformation.IsOSPlatform(OSPlatform.OSX)) return false;
        if (args != null && Array.IndexOf(args, "--no-mac-setup-check") >= 0) return false;

        var bundleRoot = ResolveBundleRoot();
        if (bundleRoot == null) return false;
        var helperExecutable = ResolveHelperExecutable(bundleRoot);
        if (helperExecutable == null) return false;

        var versionPath = Path.Combine(bundleRoot, "Contents", "Resources", SetupVersionFileName);
        if (!File.Exists(versionPath)) return false;
        string bundledVersion;
        try
        {
            bundledVersion = File.ReadAllText(versionPath).Trim();
        }
        catch
        {
            return false;
        }
        if (bundledVersion.Length == 0) return false;

        if (IsToolsReady(bundledVersion)) return false;

        var arguments = Directory.Exists(ToolsDirectory) ? new List<string> { "--auto" } : new List<string>();
        return Launch(helperExecutable, arguments);
    }

    public static bool OpenUninstaller()
    {
        if (!RuntimeInformation.IsOSPlatform(OSPlatform.OSX)) return false;
        var bundleRoot = ResolveBundleRoot();
        if (bundleRoot == null) return false;
        var helperExecutable = ResolveHelperExecutable(bundleRoot);
        if (helperExecutable == null) return false;
        return Launch(helperExecutable, new List<string> { "--uninstall" });
    }

    private static string? ResolveHelperExecutable(string bundleRoot)
    {
        var helperApp = Path.Combine(bundleRoot, "Contents", "Helpers", "TaixSetup.app");
        var executable = Path.Combine(helperApp, "Contents", "MacOS", "TaixSetup");
        return File.Exists(executable) ? executable : null;
    }

    private static string? ResolveBundleRoot()
    {
        var executable = Environment.ProcessPath;
        if (string.IsNullOrEmpty(executable)) return null;
        var macosDir = Path.GetDirectoryName(executable);
        if (string.IsNullOrEmpty(macosDir)) return null;
        var contentsDir = Path.GetDirectoryName(macosDir);
        if (string.IsNullOrEmpty(contentsDir)) return null;
        var bundleRoot = Path.GetDirectoryName(contentsDir);
        if (string.IsNullOrEmpty(bundleRoot)) return null;
        if (!string.Equals(Path.GetFileName(macosDir), "MacOS", StringComparison.Ordinal)) return null;
        if (!string.Equals(Path.GetFileName(contentsDir), "Contents", StringComparison.Ordinal)) return null;
        return bundleRoot;
    }

    private static bool IsToolsReady(string bundledVersion)
    {
        try
        {
            var marker = Path.Combine(ToolsDirectory, ".taix-version");
            if (!File.Exists(marker)) return false;
            if (!string.Equals(File.ReadAllText(marker).Trim(), bundledVersion, StringComparison.Ordinal)) return false;
            foreach (var name in RequiredTools)
            {
                if (!File.Exists(Path.Combine(ToolsDirectory, name))) return false;
            }
            return true;
        }
        catch
        {
            return false;
        }
    }

    private static bool Launch(string fileName, List<string> arguments)
    {
        try
        {
            var startInfo = new ProcessStartInfo
            {
                FileName = fileName,
                UseShellExecute = false,
                CreateNoWindow = true,
            };
            foreach (var argument in arguments)
            {
                startInfo.ArgumentList.Add(argument);
            }
            Process.Start(startInfo);
            return true;
        }
        catch
        {
            return false;
        }
    }
}
