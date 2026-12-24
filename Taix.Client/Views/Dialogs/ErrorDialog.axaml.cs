using System;
using System.Diagnostics;
using System.IO;
using Avalonia.Controls;
using Avalonia.Interactivity;
using Taix.Client.Platform;

namespace Taix.Client.Views.Dialogs;

public partial class ErrorDialog : Window
{
    private readonly string? _logFilePath;

    public ErrorDialog() : this(null)
    {
    }

    public ErrorDialog(string? logFilePath)
    {
        InitializeComponent();
        _logFilePath = logFilePath;
    }

    private void LogHyperlinkClick(object sender, RoutedEventArgs e)
    {
        if (!string.IsNullOrEmpty(_logFilePath) && File.Exists(_logFilePath))
            PlatformHelper.OpenFileInExplorer(_logFilePath);
    }

    private void IssuesHyperlinkClick(object sender, RoutedEventArgs e)
    {
        try
        {
            Process.Start(new ProcessStartInfo("https://github.com/NLick47/Taix/issues/new")
                { UseShellExecute = true });
        }
        catch (Exception)
        {
        }
    }

    private void Button_Click(object sender, RoutedEventArgs e)
    {
        Process.Start(new ProcessStartInfo("https://github.com/NLick47/Taix") { UseShellExecute = true });
        Close();
    }
}