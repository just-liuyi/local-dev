//! Windows 上的两个小工具：让图形界面只开一个，以及让命令行模式能输出到父终端。

use std::ffi::c_void;
use std::ptr;

const ERROR_ALREADY_EXISTS: u32 = 183;
const ATTACH_PARENT_PROCESS: u32 = 0xFFFF_FFFF;
const SW_RESTORE: i32 = 9;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateMutexW(attrs: *mut c_void, owner: i32, name: *const u16) -> *mut c_void;
    fn GetLastError() -> u32;
    fn AttachConsole(pid: u32) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn FindWindowW(class: *const u16, title: *const u16) -> *mut c_void;
    fn ShowWindow(hwnd: *mut c_void, cmd: i32) -> i32;
    fn SetForegroundWindow(hwnd: *mut c_void) -> i32;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 拿到单实例锁。已经有一个窗口在跑时返回 `false`，并尽量把那个窗口提到前面。
pub fn acquire(title: &str) -> bool {
    let name = wide("Local\\local-dev-single-instance");
    // 句柄故意不关闭：只要进程还活着，这个名字就一直被占着。
    let handle = unsafe { CreateMutexW(ptr::null_mut(), 1, name.as_ptr()) };
    if handle.is_null() {
        // 创建失败（权限之类）时不阻止启动。
        return true;
    }
    if unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
        return true;
    }
    let title = wide(title);
    let hwnd = unsafe { FindWindowW(ptr::null(), title.as_ptr()) };
    if !hwnd.is_null() {
        unsafe {
            ShowWindow(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
        }
    }
    false
}

/// 图形界面用 windows 子系统启动，命令行模式要把输出接回运行它的终端。
/// 父进程没有终端（比如从 Git Bash 的管道里跑）时它自己会失败，忽略即可。
pub fn attach_console() {
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}
