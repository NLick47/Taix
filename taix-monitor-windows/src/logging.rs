#[cfg(debug_assertions)]
#[macro_export]
macro_rules! monitor_log {
    ($level:literal, $($arg:tt)*) => {
        eprintln!("[{}] {}", $level, format_args!($($arg)*))
    };
}

#[cfg(not(debug_assertions))]
#[macro_export]
macro_rules! monitor_log {
    ($level:literal, $($arg:tt)*) => { () };
}

macro_rules! debug {
    (target: $target:literal, $($arg:tt)*) => { $crate::monitor_log!("DEBUG", $($arg)*) };
    ($($arg:tt)*) => { $crate::monitor_log!("DEBUG", $($arg)*) };
}

macro_rules! info {
    (target: $target:literal, $($arg:tt)*) => { $crate::monitor_log!("INFO", $($arg)*) };
    ($($arg:tt)*) => { $crate::monitor_log!("INFO", $($arg)*) };
}

macro_rules! warn {
    (target: $target:literal, $($arg:tt)*) => { $crate::monitor_log!("WARN", $($arg)*) };
    ($($arg:tt)*) => { $crate::monitor_log!("WARN", $($arg)*) };
}

macro_rules! error {
    (target: $target:literal, $($arg:tt)*) => { $crate::monitor_log!("ERROR", $($arg)*) };
    ($($arg:tt)*) => { $crate::monitor_log!("ERROR", $($arg)*) };
}

