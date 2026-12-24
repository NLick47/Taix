import AppKit

let rawArguments = CommandLine.arguments
if rawArguments.contains("--cli") || rawArguments.contains("--help") || rawArguments.contains("-h")
{
  exit(CLI.run(rawArguments))
}

let application = NSApplication.shared
let appDelegate = AppDelegate()
application.delegate = appDelegate
application.setActivationPolicy(.regular)
application.run()
