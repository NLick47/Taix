using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.IO;
using System.Text;
using System.Threading.Tasks;
using Timer = System.Timers.Timer;

namespace Taix.Client.Logging;

public class FileLogger : ILogger, IDisposable
{
    private const string LogFileName = "taix-client.log";
    private readonly FileLoggerOptions _options;
    private readonly ConcurrentQueue<string> _queue = new();
    private readonly Timer? _autoSaveTimer;
    private readonly object _writeLock = new();

    public FileLogger(Action<FileLoggerOptions>? configure = null)
    {
        _options = new FileLoggerOptions();
        configure?.Invoke(_options);

        _autoSaveTimer = new Timer(_options.AutoSaveInterval);
        _autoSaveTimer.Elapsed += (_, _) => Flush();
        _autoSaveTimer.AutoReset = true;
        _autoSaveTimer.Start();
    }

    public string LogFilePath => Path.Combine(ResolveLogDirectory(), LogFileName);

    public void Debug(string message) => Enqueue("DEBUG", message);

    public void Info(string message) => Enqueue("INFO", message);

    public void Warn(string message) => Enqueue("WARN", message);
    


    public void Error(string message, Exception? exception = null)
    {
        var fullMessage = exception is not null
            ? $"{message}\r\nException: {exception}"
            : message;
        Enqueue("ERROR", fullMessage);
    }

    public void Flush()
    {
        try
        {
            lock (_writeLock)
            {
                var logs = new List<string>();
                while (_queue.TryDequeue(out var log))
                {
                    logs.Add(log);
                }

                if (logs.Count == 0)
                    return;

                var dir = ResolveLogDirectory();
                Directory.CreateDirectory(dir);

                var file = Path.Combine(dir, LogFileName);
                var content = string.Join("", logs);
                var header = $"# Log started at {DateTime.Now:yyyy-MM-dd HH:mm:ss}\r\n";
                var existing = File.Exists(file) ? new FileInfo(file).Length : 0;
                var maxBytes = _options.MaxLogFileBytes;
                var reset = existing == 0
                    || (maxBytes > 0 && existing + Encoding.UTF8.GetByteCount(content) > maxBytes);

                if (reset)
                {
                    File.WriteAllText(file, header + content, Encoding.UTF8);
                }
                else
                {
                    File.AppendAllText(file, content, Encoding.UTF8);
                }
            }
        }
        catch (Exception)
        {
            // ignored
        }
    }

    public void Dispose()
    {
        Flush();
        _autoSaveTimer?.Stop();
        _autoSaveTimer?.Dispose();
    }

    private void Enqueue(string level, string message)
    {
        var log = $"[{level}] {DateTime.Now:yyyy-MM-dd HH:mm:ss}\r\n{message}\r\n------------------------\r\n\r\n";
        _queue.Enqueue(log);

        if (_options.WriteToConsole)
        {
            Console.Write(log);
        }

        if (_queue.Count >= _options.SaveThreshold)
        {
            Task.Run(Flush);
        }
    }

    private string ResolveLogDirectory()
    {
        var configured = _options.LogDirectory;
        return Path.IsPathRooted(configured)
            ? configured
            : Path.Combine(AppDomain.CurrentDomain.BaseDirectory, configured);
    }
}
