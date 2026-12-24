namespace Taix.Client.Logging;

public class FileLoggerOptions
{
    public string LogDirectory { get; set; } = "Logs";

    public long MaxLogFileBytes { get; set; } = 5 * 1024 * 1024;

    public double AutoSaveInterval { get; set; } = 1000 * 60 * 5;

    public int SaveThreshold { get; set; } = 50;

    public bool WriteToConsole { get; set; } = true;
}
