//! `vodka-tube.exe`: VODKA Tube's browser. A WebView2 window off the
//! desktop's edge showing YouTube or YouTube Music as a phone would, driven
//! by command lines on its standard input and sharing its picture
//! (`larp_tube::proto` has both). The profile folder keeps the player's
//! sign-in between runs; `show` brings the window onto the desktop, with the
//! sites as a desktop browser gets them, to sign in or to browse by mouse.

#[cfg(windows)]
mod capture;

#[cfg(not(windows))]
fn main() {
    eprintln!("vodka-tube runs on Windows only");
    std::process::exit(1);
}

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    match app::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            println!("error {e}");
            eprintln!("vodka-tube: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(windows)]
mod app {
    use std::cell::RefCell;
    use std::io::BufRead;
    use std::path::PathBuf;
    use std::sync::mpsc;

    use larp_tube::proto::json_string;
    use webview2_com::Microsoft::Web::WebView2::Win32::*;
    use webview2_com::{
        AddScriptToExecuteOnDocumentCreatedCompletedHandler, CallDevToolsProtocolMethodCompletedHandler, CoTaskMemPWSTR,
        CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
        CreateCoreWebView2EnvironmentCompletedHandler, ExecuteScriptCompletedHandler, NewWindowRequestedEventHandler,
        ScriptDialogOpeningEventHandler, WebMessageReceivedEventHandler,
    };
    use windows::Win32::Foundation::{E_POINTER, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetProcessDpiAwarenessContext};
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::{HSTRING, Interface, PCWSTR, PWSTR, w};

    use crate::capture::{Capture, Shared};

    type Error = Box<dyn std::error::Error>;

    /// A thread message that says commands wait in the channel.
    const WM_COMMANDS: u32 = WM_APP + 1;
    /// Where the window stands while nobody is to see it.
    const AWAY: (i32, i32) = (-20_000, -20_000);
    /// The window's size while it shows on the desktop.
    const SHOWN: (i32, i32) = (1180, 820);
    /// The phone's width in the page's own units: the picture's width over
    /// this is the page's scale.
    const PHONE_WIDTH: f64 = 400.0;

    /// Chromium's switches: sound without a click first, and no slowing or
    /// stopping of a page whose window nobody sees.
    const BROWSER_ARGUMENTS: &str = "--autoplay-policy=no-user-gesture-required \
        --disable-features=CalculateNativeWinOcclusion \
        --disable-backgrounding-occluded-windows \
        --disable-renderer-backgrounding \
        --disable-background-timer-throttling";

    struct Options {
        name: String,
        profile: PathBuf,
        size: (u32, u32),
        url: String,
        muted: bool,
        show: bool,
    }

    fn options() -> Result<Options, Error> {
        let mut o = Options {
            name: "default".into(),
            profile: std::env::current_exe()?.parent().unwrap_or(std::path::Path::new(".")).join("tube").join("profile"),
            size: (450, 800),
            url: "https://music.youtube.com/".into(),
            muted: false,
            show: false,
        };
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            let mut value = || args.next().ok_or_else(|| format!("{arg} takes a value"));
            match arg.as_str() {
                "--name" => o.name = value()?,
                "--profile" => o.profile = value()?.into(),
                "--url" => o.url = value()?,
                "--size" => o.size = size(&value()?).ok_or("--size takes <width>x<height>, each 64 to 1440")?,
                "--muted" => o.muted = true,
                "--show" => o.show = true,
                other => return Err(format!("unknown argument {other}").into()),
            }
        }
        Ok(o)
    }

    fn size(text: &str) -> Option<(u32, u32)> {
        let (w, h) = text.split_once(['x', ' '])?;
        let (w, h) = (w.trim().parse().ok()?, h.trim().parse().ok()?);
        let side = 64..=larp_tube::proto::MAX_SIDE;
        (side.contains(&w) && side.contains(&h)).then_some((w, h))
    }

    struct App {
        hwnd: HWND,
        controller: ICoreWebView2Controller,
        webview: ICoreWebView2,
        shared: &'static Shared,
        /// The picture's size while the window is away.
        size: (u32, u32),
        shown: bool,
        /// The browser's major version, for the phone's user agent.
        major: u32,
        /// How loud the stereo is set, 0 to 100, once the layer has said:
        /// each new page is told at its start (`page`), before it plays.
        volume: Option<u32>,
    }

    thread_local! {
        static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    }

    unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match message {
            WM_SIZE => {
                // Not while a command holds the app: it sets the bounds itself.
                APP.with(|app| {
                    if let Ok(app) = app.try_borrow()
                        && let Some(app) = app.as_ref()
                    {
                        app.fit();
                    }
                });
                LRESULT(0)
            }
            WM_CLOSE => {
                // The window's close box puts it away; `quit` ends the helper.
                // SAFETY: a thread message to this thread.
                unsafe {
                    let _ = PostThreadMessageW(GetCurrentThreadId(), WM_COMMANDS, WPARAM(1), LPARAM(0));
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                // SAFETY: plain call on the window's thread.
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            // SAFETY: the default for everything else.
            _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
        }
    }

    impl App {
        /// The browser fills the window.
        fn fit(&self) {
            let mut rect = RECT::default();
            // SAFETY: this thread's window and controller.
            unsafe {
                let _ = GetClientRect(self.hwnd, &mut rect);
                let _ = self.controller.SetBounds(rect);
            }
        }

        /// The browser draws `scale` pixels to one of the page's units,
        /// whatever the display's own scale is: an emulated page is laid
        /// out in the units of the window it is in, so a picture of a set
        /// size in pixels holds a whole phone's page only at a scale of ours.
        fn raster(&self, scale: f64) {
            // SAFETY: this thread's controller.
            let done = self.controller.cast::<ICoreWebView2Controller3>().and_then(|c| unsafe {
                c.SetShouldDetectMonitorScaleChanges(false)?;
                c.SetBoundsMode(COREWEBVIEW2_BOUNDS_MODE_USE_RAW_PIXELS)?;
                c.SetRasterizationScale(scale)
            });
            if let Err(e) = done {
                println!("error scale: {e}");
            }
        }

        /// A DevTools call nobody waits for; a failure is an `error` line.
        fn cdp(&self, method: &str, params: &str) {
            let name = method.to_string();
            let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, _json| {
                if let Err(e) = result {
                    println!("error {name}: {e}");
                }
                Ok(())
            }));
            // SAFETY: this thread's webview; the strings live through the call.
            if let Err(e) = unsafe { self.webview.CallDevToolsProtocolMethod(&HSTRING::from(method), &HSTRING::from(params), &handler) } {
                println!("error {method}: {e}");
            }
        }

        /// Runs `js` in the page; with `tell`, its value comes back as an
        /// `eval` line.
        fn eval(&self, js: &str, tell: bool) {
            let handler = ExecuteScriptCompletedHandler::create(Box::new(move |result, json| {
                match result {
                    Ok(()) if tell => println!("eval {json}"),
                    Ok(()) => {}
                    Err(e) => println!("error script: {e}"),
                }
                Ok(())
            }));
            // SAFETY: as above.
            if let Err(e) = unsafe { self.webview.ExecuteScript(&HSTRING::from(js), &handler) } {
                println!("error script: {e}");
            }
        }

        fn navigate(&self, url: &str) {
            // SAFETY: as above.
            if let Err(e) = unsafe { self.webview.Navigate(&HSTRING::from(url)) } {
                println!("error nav: {e}");
            }
        }

        /// Opens the page again, as the browser it has just become gets it (a
        /// phone's, a desktop's): at the track it plays, where the page
        /// script knows one, so that what was picked in the window on the
        /// desktop is what plays on once the window is put away; else the
        /// page as it is, loaded again.
        fn reopen(&self) {
            let webview = self.webview.clone();
            let handler = ExecuteScriptCompletedHandler::create(Box::new(move |result, json| {
                // The script's value is a JSON string: an address of the
                // sites' own, with nothing in it that JSON writes otherwise.
                let url = result.ok().and_then(|()| {
                    let url = json.trim().strip_prefix('"')?.strip_suffix('"')?;
                    (url.starts_with("https://") && url.len() <= 600 && !url.contains(['"', '\\', ' '])).then(|| url.to_string())
                });
                // SAFETY: the handler runs on the webview's thread.
                let done = unsafe {
                    match &url {
                        Some(url) => webview.Navigate(&HSTRING::from(url.as_str())),
                        None => webview.Reload(),
                    }
                };
                if let Err(e) = done {
                    println!("error reopen: {e}");
                }
                Ok(())
            }));
            // SAFETY: this thread's webview; the string lives through the call.
            let asked = unsafe { self.webview.ExecuteScript(&HSTRING::from("window.__vt && __vt.here ? __vt.here() : ''"), &handler) };
            if asked.is_err() {
                // SAFETY: as above.
                let _ = unsafe { self.webview.Reload() };
            }
        }

        /// The page's scale and its size in its own units, as a phone.
        fn phone(&self) -> (f64, f64, f64) {
            let scale = (f64::from(self.size.0) / PHONE_WIDTH).clamp(1.0, 3.0);
            (scale, (f64::from(self.size.0) / scale).round(), (f64::from(self.size.1) / scale).round())
        }

        /// Makes the page a phone's (its size, touch, an Android browser's
        /// name), or a desktop browser's again.
        fn emulate(&self, phone: bool) {
            if phone {
                let (scale, width, height) = self.phone();
                let major = self.major;
                self.cdp(
                    "Emulation.setDeviceMetricsOverride",
                    &format!(r#"{{"width":{width},"height":{height},"deviceScaleFactor":{scale},"mobile":true}}"#),
                );
                let agent = format!(
                    "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{major}.0.0.0 Mobile Safari/537.36"
                );
                self.cdp(
                    "Emulation.setUserAgentOverride",
                    &format!(
                        r#"{{"userAgent":{},"platform":"Linux armv81","userAgentMetadata":{{"platform":"Android","platformVersion":"14.0.0","architecture":"","model":"Pixel 8","mobile":true,"brands":[{{"brand":"Chromium","version":"{major}"}},{{"brand":"Google Chrome","version":"{major}"}},{{"brand":"Not?A_Brand","version":"99"}}]}}}}"#,
                        json_string(&agent)
                    ),
                );
                self.cdp("Emulation.setTouchEmulationEnabled", r#"{"enabled":true,"maxTouchPoints":5}"#);
            } else {
                self.cdp("Emulation.clearDeviceMetricsOverride", "{}");
                self.cdp("Emulation.setUserAgentOverride", r#"{"userAgent":""}"#);
                self.cdp("Emulation.setTouchEmulationEnabled", r#"{"enabled":false}"#);
            }
            self.cdp("Emulation.setFocusEmulationEnabled", r#"{"enabled":true}"#);
        }

        /// Puts the window away at the picture's size, a phone's page in it.
        fn put_away(&mut self) {
            self.shown = false;
            // SAFETY: this thread's window.
            unsafe {
                SetWindowLongPtrW(self.hwnd, GWL_STYLE, (WS_POPUP | WS_VISIBLE).0 as isize);
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE).0 as isize);
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_BOTTOM),
                    AWAY.0,
                    AWAY.1,
                    self.size.0 as i32,
                    self.size.1 as i32,
                    SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                );
            }
            self.raster(self.phone().0);
            self.fit();
            self.emulate(true);
        }

        /// Brings the window onto the desktop with a frame, a desktop
        /// browser's page in it.
        fn show(&mut self) {
            self.shown = true;
            let style = WS_OVERLAPPEDWINDOW | WS_VISIBLE;
            let mut rect = RECT { left: 0, top: 0, right: SHOWN.0, bottom: SHOWN.1 };
            // SAFETY: this thread's window.
            unsafe {
                let _ = AdjustWindowRectEx(&mut rect, style, false, WS_EX_APPWINDOW);
                let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
                let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
                SetWindowLongPtrW(self.hwnd, GWL_STYLE, style.0 as isize);
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, WS_EX_APPWINDOW.0 as isize);
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOP),
                    ((sw - w) / 2).max(0),
                    ((sh - h) / 2).max(0),
                    w,
                    h,
                    SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                );
                let _ = SetForegroundWindow(self.hwnd);
            }
            // SAFETY: as above.
            self.raster(f64::from(unsafe { GetDpiForWindow(self.hwnd) }.max(96)) / 96.0);
            self.fit();
            self.emulate(false);
        }

        /// One command line. True when the helper is to end.
        fn command(&mut self, line: &str) -> bool {
            let line = line.trim();
            let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
            let rest = rest.trim();
            let ms = || rest.parse::<u32>().unwrap_or(0);
            match word {
                "" => {}
                "quit" => return true,
                "nav" => self.navigate(rest),
                "play" => self.eval(&format!("window.__vt ? __vt.play({}) : 'no page script'", ms()), true),
                "start" => self.eval(&format!("window.__vt ? __vt.start({}) : 'no page script'", ms()), true),
                "pause" => self.eval(&format!("window.__vt ? __vt.pause({}) : 'no page script'", ms()), false),
                "toggle" => self.eval(&format!("window.__vt ? __vt.toggle({}) : 'no page script'", ms()), false),
                "volume" => {
                    let level = ms().min(100);
                    self.volume = Some(level);
                    self.eval(&format!("window.__vt ? __vt.volume({}) : 'no page script'", f64::from(level) / 100.0), false);
                }
                // A new page's script has started: as loud as the last.
                "page" => {
                    if let Some(level) = self.volume {
                        self.eval(&format!("window.__vt ? __vt.volume({}) : 'no page script'", f64::from(level) / 100.0), false);
                    }
                }
                "blur" => self.eval("window.__vt ? __vt.blur() : 'no page script'", false),
                "next" => self.eval("window.__vt ? __vt.next() : 'no page script'", true),
                "prev" => self.eval("window.__vt ? __vt.prev() : 'no page script'", true),
                "eval" => self.eval(rest, true),
                "mute" => {
                    // SAFETY: this thread's webview.
                    let done = self.webview.cast::<ICoreWebView2_8>().and_then(|w| unsafe { w.SetIsMuted(rest != "0") });
                    if let Err(e) = done {
                        println!("error mute: {e}");
                    }
                }
                "size" => match size(rest) {
                    Some(size) => {
                        self.size = size;
                        if !self.shown {
                            self.put_away();
                        }
                    }
                    None => println!("error size takes <width> <height>, each 64 to 1440"),
                },
                "show" => {
                    self.show();
                    // The page as a desktop browser gets it.
                    self.reopen();
                    println!("shown");
                }
                "hide" => {
                    if self.shown {
                        self.put_away();
                        self.reopen();
                    }
                    println!("hidden");
                }
                "back" => {
                    // SAFETY: as above.
                    let _ = unsafe { self.webview.GoBack() };
                }
                "reload" => {
                    // SAFETY: as above.
                    let _ = unsafe { self.webview.Reload() };
                }
                "tap" => {
                    let mut at = rest.split_whitespace().filter_map(|v| v.parse::<f64>().ok());
                    let (Some(x), Some(y)) = (at.next(), at.next()) else {
                        println!("error tap takes <x> <y>, each 0 to 1");
                        return false;
                    };
                    let (_, width, height) = self.phone();
                    let point = format!(r#"{{"x":{},"y":{}}}"#, (x * width).round(), (y * height).round());
                    self.cdp("Input.dispatchTouchEvent", &format!(r#"{{"type":"touchStart","touchPoints":[{point}]}}"#));
                    self.cdp("Input.dispatchTouchEvent", r#"{"type":"touchEnd","touchPoints":[]}"#);
                }
                "scroll" => {
                    let steps = rest.parse::<f64>().unwrap_or(0.0);
                    let (_, width, height) = self.phone();
                    self.cdp(
                        "Input.synthesizeScrollGesture",
                        &format!(
                            r#"{{"x":{},"y":{},"yDistance":{},"speed":2400,"gestureSourceType":"touch"}}"#,
                            (width / 2.0).round(),
                            (height / 2.0).round(),
                            (-steps * height / 4.0).round()
                        ),
                    );
                }
                "key" => match key(rest) {
                    Some((code, text)) => {
                        let name = json_string(rest);
                        let text = text.map(|t| format!(r#","text":{}"#, json_string(t))).unwrap_or_default();
                        self.cdp(
                            "Input.dispatchKeyEvent",
                            &format!(
                                r#"{{"type":"keyDown","key":{name},"code":{name},"windowsVirtualKeyCode":{code},"nativeVirtualKeyCode":{code}{text}}}"#
                            ),
                        );
                        self.cdp(
                            "Input.dispatchKeyEvent",
                            &format!(
                                r#"{{"type":"keyUp","key":{name},"code":{name},"windowsVirtualKeyCode":{code},"nativeVirtualKeyCode":{code}}}"#
                            ),
                        );
                    }
                    None => println!("error key: no key named {rest}"),
                },
                "text" => self.cdp("Input.insertText", &format!(r#"{{"text":{}}}"#, json_string(rest))),
                "shot" => match self.shared.snapshot() {
                    Some((width, height, pixels)) => match std::fs::write(rest, bmp(width, height, &pixels)) {
                        Ok(()) => println!("shot {width}x{height} picture {} {rest}", self.shared.pictures()),
                        Err(e) => println!("error shot: {e}"),
                    },
                    None => println!("error shot: no picture yet"),
                },
                other => println!("error unknown command {other}"),
            }
            false
        }
    }

    /// A key's Windows code, and the text it types if any.
    fn key(name: &str) -> Option<(u32, Option<&'static str>)> {
        Some(match name {
            "Enter" => (13, Some("\r")),
            "Escape" => (27, None),
            "Backspace" => (8, None),
            "Tab" => (9, None),
            "Space" => (32, Some(" ")),
            "ArrowLeft" => (37, None),
            "ArrowUp" => (38, None),
            "ArrowRight" => (39, None),
            "ArrowDown" => (40, None),
            "PageUp" => (33, None),
            "PageDown" => (34, None),
            "Home" => (36, None),
            "End" => (35, None),
            _ => return None,
        })
    }

    /// A 32-bit BMP file of BGRA rows, top row first.
    fn bmp(width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(54 + pixels.len());
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&(54 + pixels.len() as u32).to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&54u32.to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&(width as i32).to_le_bytes());
        out.extend_from_slice(&(-(height as i32)).to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&[0; 24]);
        out.extend_from_slice(pixels);
        out
    }

    fn pointer_error() -> windows::core::Error {
        windows::core::Error::from(E_POINTER)
    }

    pub fn run() -> Result<(), Error> {
        let options = options()?;
        std::fs::create_dir_all(&options.profile)?;
        // SAFETY: start-up calls on the thread that owns the window from here on.
        let hwnd = unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            let class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                lpszClassName: w!("VodkaTube"),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            };
            RegisterClassW(&class);
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("VodkaTube"),
                w!("Moonshine Tube"),
                WS_POPUP,
                AWAY.0,
                AWAY.1,
                options.size.0 as i32,
                options.size.1 as i32,
                None,
                None,
                Some(instance),
                None,
            )?
        };

        let environment = {
            let (tx, rx) = mpsc::channel();
            let browser = CoreWebView2EnvironmentOptions::default();
            // SAFETY: nothing else holds the options yet.
            unsafe { browser.set_additional_browser_arguments(BROWSER_ARGUMENTS.to_string()) };
            let browser: ICoreWebView2EnvironmentOptions = browser.into();
            let profile = HSTRING::from(options.profile.as_os_str());
            CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
                Box::new(move |handler| {
                    // SAFETY: the strings and options live through the call.
                    unsafe { CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &profile, &browser, &handler) }
                        .map_err(webview2_com::Error::WindowsError)
                }),
                Box::new(move |result, environment| {
                    result?;
                    let _ = tx.send(environment.ok_or_else(pointer_error));
                    Ok(())
                }),
            )?;
            rx.recv()??
        };
        let major = {
            let mut version = PWSTR::null();
            // SAFETY: the environment fills a string this frees.
            unsafe { environment.BrowserVersionString(&mut version)? };
            let version = CoTaskMemPWSTR::from(version).to_string();
            version.split('.').next().and_then(|v| v.parse().ok()).unwrap_or(140)
        };
        let controller = {
            let (tx, rx) = mpsc::channel();
            CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
                Box::new(move |handler| {
                    // SAFETY: this thread's window.
                    unsafe { environment.CreateCoreWebView2Controller(hwnd, &handler) }.map_err(webview2_com::Error::WindowsError)
                }),
                Box::new(move |result, controller| {
                    result?;
                    let _ = tx.send(controller.ok_or_else(pointer_error));
                    Ok(())
                }),
            )?;
            rx.recv()??
        };
        // SAFETY: this thread's controller and webview from here on.
        let webview = unsafe {
            controller.SetIsVisible(true)?;
            let webview = controller.CoreWebView2()?;
            let settings = webview.Settings()?;
            settings.SetIsStatusBarEnabled(false)?;
            settings.SetAreDefaultContextMenusEnabled(false)?;
            // No dialog boxes of the browser's own: one that comes up while
            // the window is away is seen by nobody, and the page stands
            // still behind it until it is answered (`ScriptDialogOpening`
            // below answers instead).
            settings.SetAreDefaultScriptDialogsEnabled(false)?;
            webview
        };
        if options.muted {
            // SAFETY: as above.
            unsafe { webview.cast::<ICoreWebView2_8>()?.SetIsMuted(true)? };
        }
        // The page script, in every page before its own.
        AddScriptToExecuteOnDocumentCreatedCompletedHandler::wait_for_async_operation(
            Box::new({
                let webview = webview.clone();
                move |handler| {
                    // SAFETY: as above.
                    unsafe { webview.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(include_str!("page.js")), &handler) }
                        .map_err(webview2_com::Error::WindowsError)
                }
            }),
            Box::new(|result, _id| result),
        )?;
        // Command lines arrive on a thread of their own, or from the page's
        // keyboard, and wake this thread.
        let (tx, rx) = mpsc::channel::<String>();
        // SAFETY: plain call.
        let thread = unsafe { GetCurrentThreadId() };
        let mut token = Default::default();
        // SAFETY: as above; the handlers run on this thread.
        unsafe {
            // What the page script tells: a `state` line (an object), a key
            // of its keyboard (a string: `text <c>` or `key <name>`, typed
            // into the page as those commands do), or that it has started in
            // a new page (`page`); nothing else is taken from a page.
            let keys = tx.clone();
            webview.add_WebMessageReceived(
                &WebMessageReceivedEventHandler::create(Box::new(move |_webview, args| {
                    if let Some(args) = args {
                        let mut message = PWSTR::null();
                        if args.TryGetWebMessageAsString(&mut message).is_ok() {
                            let line = CoTaskMemPWSTR::from(message).to_string();
                            if (line == "page" || line.starts_with("text ") || line.starts_with("key ")) && line.len() <= 40 && !line.contains(['\r', '\n']) {
                                let _ = keys.send(line);
                                let _ = PostThreadMessageW(thread, WM_COMMANDS, WPARAM(0), LPARAM(0));
                            }
                        } else if args.WebMessageAsJson(&mut message).is_ok() {
                            println!("state {}", CoTaskMemPWSTR::from(message));
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            // A page's dialog box is answered here, at once. "Leave site?"
            // (YouTube Music asks it when a page that plays is left or
            // loaded again): yes. A notice: read. A question or a prompt is
            // left unanswered, which the page takes as a no.
            webview.add_ScriptDialogOpening(
                &ScriptDialogOpeningEventHandler::create(Box::new(|_webview, args| {
                    if let Some(args) = args {
                        let mut kind = COREWEBVIEW2_SCRIPT_DIALOG_KIND::default();
                        args.Kind(&mut kind)?;
                        let (name, accept) = match kind {
                            COREWEBVIEW2_SCRIPT_DIALOG_KIND_BEFOREUNLOAD => ("leave", true),
                            COREWEBVIEW2_SCRIPT_DIALOG_KIND_ALERT => ("notice", true),
                            COREWEBVIEW2_SCRIPT_DIALOG_KIND_CONFIRM => ("question", false),
                            _ => ("prompt", false),
                        };
                        println!("dialog {name}: {}", if accept { "accepted" } else { "declined" });
                        if accept {
                            args.Accept()?;
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            // A link that asks for a window of its own opens in this one.
            webview.add_NewWindowRequested(
                &NewWindowRequestedEventHandler::create(Box::new(|webview, args| {
                    if let (Some(webview), Some(args)) = (webview, args) {
                        let mut uri = PWSTR::null();
                        args.Uri(&mut uri)?;
                        let uri = CoTaskMemPWSTR::from(uri);
                        args.SetHandled(true)?;
                        webview.Navigate(*uri.as_ref().as_pcwstr())?;
                    }
                    Ok(())
                })),
                &mut token,
            )?;
        }

        let shared: &'static Shared = Box::leak(Box::new(Shared::create(&options.name)?));
        let mut app = App { hwnd, controller, webview, shared, size: options.size, shown: false, major, volume: None };
        if options.show {
            app.show();
        } else {
            app.put_away();
        }
        let _capture = match Capture::start(hwnd, shared) {
            Ok(capture) => Some(capture),
            Err(e) => {
                println!("error capture: {e}");
                None
            }
        };
        app.navigate(&options.url);
        APP.with(|a| *a.borrow_mut() = Some(app));
        println!("ready browser {major} picture {}x{}", options.size.0, options.size.1);

        std::thread::Builder::new().name("vodka-tube commands".into()).spawn(move || {
            let wake = || {
                // SAFETY: a thread message to the window's thread.
                unsafe {
                    let _ = PostThreadMessageW(thread, WM_COMMANDS, WPARAM(0), LPARAM(0));
                }
            };
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    return;
                }
                wake();
            }
            // Whoever started the helper is gone, or closed its input.
            let _ = tx.send("quit".into());
            wake();
        })?;

        let mut message = MSG::default();
        // SAFETY: this thread's message loop.
        unsafe {
            while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                if message.hwnd.0.is_null() && message.message == WM_COMMANDS {
                    let quit = APP.with(|app| {
                        let mut app = app.borrow_mut();
                        let Some(app) = app.as_mut() else { return true };
                        if message.wParam.0 == 1 {
                            // The window's close box.
                            return app.command("hide");
                        }
                        let mut quit = false;
                        while let Ok(line) = rx.try_recv() {
                            quit |= app.command(&line);
                        }
                        quit
                    });
                    if quit {
                        break;
                    }
                    continue;
                }
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        if let Some(app) = APP.with(|app| app.borrow_mut().take()) {
            // SAFETY: this thread's controller and window.
            unsafe {
                let _ = app.controller.Close();
                let _ = DestroyWindow(app.hwnd);
            }
        }
        Ok(())
    }
}
