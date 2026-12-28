# Pinpane — Technical Implementation Plan

> **Revision 2 (2026-12-23).** Reviewed against the current repository and platform realities.
> Main changes, marked **[R2]** in the text:
>
> 1. Added target users, use cases, success metrics and prior art (§1).
> 2. **Windows MVP uses the DWM Thumbnail API**: no capture or GPU code needed for preview (§3, §9).
> 3. **macOS MVP shows IOSurface frames on a CALayer**: Metal only if measurements require it (§3, §8.4).
> 4. **macOS permission identity**: the daemon must be a signed `.app` bundle from Phase 0, or Screen Recording permission attaches to Terminal and resets on rebuild (§8.5, §13).
> 5. New requirements: window picker, select by app/title, hide overlay from screen share, kill switch / capture indicator, hover-to-peek (§2).
> 6. Data model and backend trait tightened: units, `Option` focus, click-through as a flag, command-driven event loop (§6, §7).
> 7. Phase 0 rewritten as pass/fail spikes with exit criteria (§21).
> 8. New risks: product name conflict, TCC resets, window-ID reuse, solo scope (§23).
> 9. New §26: current repository state and next steps.

## 1. Project overview

**Project name:** Pinpane (working name)

**Project type:** Open-source desktop utility

**Supported platforms:** macOS and Windows

**Primary language:** Rust

**License:** MIT / Apache 2.0

### Vision

Bring the Android floating window experience to desktop operating systems by allowing users to display, resize, move and interact with running applications through lightweight floating windows.

### Objectives

- Float any supported application window.
- Display application content in real time.
- Allow users to continue working in other applications.
- Support interactive floating windows where technically possible.
- Provide a lightweight native experience.
- Operate without a web-based frontend.
- Keep all processing local.
- Provide a developer-friendly, extensible codebase.

### Non-goals

- Building a full desktop environment.
- Replacing the operating system's window manager.
- Building a separate graphical settings application.
- Supporting mobile operating systems.
- Providing remote desktop functionality.
- Recording or uploading captured content.
- Bypassing operating system security restrictions.

### Target users and use cases [R2]

| User | Use case | Floating feature it needs |
|---|---|---|
| Developer | Keep a terminal, build log or test runner visible while coding | Preview, small size, click-through |
| Developer | Keep a hot-reload browser or simulator preview beside the editor | Preview, cropping, aspect ratio |
| Knowledge worker | Watch a meeting, presentation or video while working on something else | Preview, opacity, hover-to-peek |
| Operator / trader | Monitor dashboards or charts | Region cropping, multiple sessions |
| Student / learner | Keep a tutorial or reference doc visible while practicing | Preview, interaction (scrolling) |
| Power user | Drive it all from scripts and hotkeys | CLI, `--json`, global shortcuts, presets |

The first three cases need preview only. That is why the preview MVP is valuable even if interactive mode proves impossible.

### Success metrics [R2]

- **MVP:** float a 1280×720 window at 30 FPS with less than 5% CPU on the reference machine, and leak no resources over a 1-hour session.
- **v1.0:** a documented compatibility matrix of 15 or more common apps per OS, no crash-class bugs open, installable through Homebrew and winget.
- **Adoption (once public):** GitHub stars, issues opened by people outside the project, and package installs. Track them by hand; there is no telemetry.

### Prior art and differentiation [R2]

Study these before building, so the project does not repeat them:

| Project | Platform | Approach | What Pinpane adds |
|---|---|---|---|
| OnTopReplica | Windows | DWM thumbnail, GUI | Cross-platform, CLI, scriptable, daemon |
| Topit and other open-source pin-window apps | macOS | ScreenCaptureKit, Swift GUI | Cross-platform, CLI, Rust core |
| Browser Picture-in-Picture | All | Video elements only | Any window, any content |
| Native macOS / Windows PiP | Per-app | Each app must implement it | Works without app support |

**Positioning:** a cross-platform, keyboard- and CLI-driven, scriptable floating-window tool, local-only and private. Do not compete on GUI polish.

---

## 2. Functional requirements

| ID | Feature | Priority |
|---|---|---|
| F01 | Enumerate available windows | P0 |
| F02 | Detect focused window | P0 |
| F03 | Real-time window capture | P0 |
| F04 | Always-on-top floating window | P0 |
| F05 | Drag and resize | P0 |
| F06 | CLI commands | P0 |
| F07 | Global keyboard shortcuts | P1 |
| F08 | Maintain aspect ratio | P1 |
| F09 | Opacity control | P1 |
| F10 | Click-through mode | P1 |
| F11 | Window content cropping | P1 |
| F12 | Mouse interaction **[R2: P2 after spike E5 — background mouse events are ignored; use Strategy B/D]** | P2 |
| F13 | Keyboard interaction **[R2: experimental — spike E5 shows keys arrive, into the app's own focused field]** | P1 |
| F14 | Minimize to floating bubble | P2 |
| F15 | Screen-edge snapping | P2 |
| F16 | Multiple floating windows | P2 |
| F17 | Persistent configuration | P1 |
| F18 | Multi-monitor support | P1 |
| F19 | Session restoration | P2 |
| F20 | Native context menu | P2 |
| F21 | Select source by app name or title match (`--app`, `--title`) **[R2]** | P0 |
| F22 | Interactive window picker (`--pick`; macOS system picker, Windows click-to-select) **[R2]** | P1 |
| F23 | Exclude floating windows from screenshots and screen sharing (optional) **[R2]** | P1 |
| F24 | Capture indicator and "stop everything" kill switch (menu bar / tray item + hotkey) **[R2]** | P1 |
| F25 | Hover-to-peek: fade the overlay while the pointer is over it **[R2]** | P2 |
| F26 | Float a screen region instead of a window **[R2]** | P2 |
| F27 | Shell completions and stable exit codes **[R2]** | P1 |

P0 = Minimum viable product.

P1 = Stable release features.

P2 = Advanced features.

Interactive input is a high-risk requirement that should be investigated early, even if it is not included in the first release.

**[R2]** F12 and F13 stay P1 only if the Phase 0 spikes (§21) pass. If they fail, they move to P2 as "focus-and-interact" (Strategy B) only.

**[R2]** F24 is P1, not P2, because §18 promises that users can always see when capture is active and stop it at once. A CLI alone does not meet that promise for a background daemon.

---

## 3. Technology stack

### Shared components

| Technology | Responsibility |
|---|---|
| Rust | Primary programming language |
| Cargo Workspace | Project organization |
| clap | CLI argument parsing |
| serde | Serialization |
| toml | Configuration |
| tracing | Structured logging |
| thiserror | Library error handling |
| anyhow | CLI error handling |
| crossbeam-channel | Thread communication where needed |
| interprocess **[R2]** | One local-socket API: Unix sockets on macOS, named pipes on Windows |
| directories **[R2]** | Per-OS config, data and runtime paths |
| clap_complete **[R2]** | Shell completions (F27) |
| proptest (dev) **[R2]** | Property tests for geometry and coordinate mapping |

Add each dependency in the phase that first needs it, not up front.

### macOS

| Technology | Responsibility |
|---|---|
| objc2 | Objective-C interoperability |
| objc2-app-kit | Native windows and events |
| objc2-screen-capture-kit **[R2]** | ScreenCaptureKit bindings (same family as objc2) |
| objc2-quartz-core, objc2-io-surface **[R2]** | CALayer display of IOSurface-backed frames |
| ScreenCaptureKit | Window capture |
| SCContentSharingPicker **[R2]** | System window picker; needs no Screen Recording permission for the picked window |
| Core Graphics | Display information and event APIs |
| Core Video | Captured frame buffers |
| Metal | GPU rendering, **only if** CALayer display misses the targets (§17) |
| Accessibility APIs | Supported application interaction |

### Windows

| Technology | Responsibility |
|---|---|
| windows-rs | Native Windows API bindings |
| Win32 | Window management |
| **DWM Thumbnail API (`DwmRegisterThumbnail`) [R2]** | **MVP preview:** DWM draws the live source into our window. No capture, GPU or frame code |
| Windows Graphics Capture | Pixel access, only when needed (e.g. minimized-source fallback, future effects) |
| Direct3D 11 | GPU textures and rendering (WGC path only) |
| DXGI | Graphics presentation (WGC path only) |
| DirectComposition | Optional composition |
| UI Automation | Supported accessibility interaction |

### Rendering decision

**[R2] Start with the least rendering code that each OS allows:**

- **Windows:** DWM thumbnails. The compositor scales, crops (`rcSource`) and applies opacity at no CPU cost. This is the method OnTopReplica uses. Move to WGC + Direct3D 11 only for a feature that needs pixels.
- **macOS:** no public thumbnail API exists (`CGWindowListCreateImage` is obsolete), so use ScreenCaptureKit. Show each frame's IOSurface by setting it as the `contents` of a CALayer. This is zero-copy and uses no shaders. Add Metal only if profiling shows a need, for example for custom scaling quality.

Avoid introducing wgpu until a shared rendering abstraction provides a measurable benefit.

Native capture APIs already produce platform-specific graphics buffers. Keeping those buffers on the GPU can reduce unnecessary memory copies.

---

## 4. System architecture

The application consists of five main layers.

### 4.1 CLI client

Responsible for:

- Parsing commands.
- Starting or connecting to the background process.
- Sending requests.
- Displaying responses and errors.

### 4.2 Background service

Responsible for:

- Managing application lifecycle.
- Maintaining active floating sessions.
- Handling global shortcuts.
- Processing IPC requests.
- Managing configuration.
- Coordinating platform backends.

The background service is a normal user-level desktop process, not a privileged system service.

### 4.3 Core engine

Responsible for:

- Platform-independent business logic.
- Window metadata.
- Session state.
- Coordinate transformations.
- Capability detection.
- Configuration validation.
- Error handling.

### 4.4 Platform backend

Responsible for:

- Enumerating native windows.
- Capturing application content.
- Creating native floating windows.
- Rendering captured frames.
- Handling platform events.
- Managing permissions.
- Providing supported input interaction.

### 4.5 Native floating window

Responsible for:

- Displaying captured content.
- Dragging and resizing.
- Maintaining always-on-top behavior.
- Handling pointer events.
- Showing minimal native controls when needed.

---

## 5. Repository structure

```text
pinpane/
├── Cargo.toml
├── Cargo.lock
├── README.md
├── CONTRIBUTING.md
├── SECURITY.md
├── CHANGELOG.md
├── LICENSE-MIT
├── LICENSE-APACHE
├── rustfmt.toml
├── crates/
│   ├── pinpane-core/
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── backend.rs
│   │       ├── window.rs
│   │       ├── capture.rs
│   │       ├── session.rs
│   │       ├── geometry.rs
│   │       ├── input.rs
│   │       ├── config.rs
│   │       └── error.rs
│   ├── pinpane-macos/
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── discovery.rs
│   │       ├── capture.rs
│   │       ├── overlay.rs
│   │       ├── renderer.rs
│   │       ├── permissions.rs
│   │       ├── input.rs
│   │       └── hotkeys.rs
│   ├── pinpane-windows/
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── discovery.rs
│   │       ├── capture.rs
│   │       ├── overlay.rs
│   │       ├── renderer.rs
│   │       ├── input.rs
│   │       └── hotkeys.rs
│   ├── pinpane-ipc/
│   │   ├── Cargo.toml
│   │   └── src/
│   ├── pinpane-daemon/
│   │   ├── Cargo.toml
│   │   └── src/
│   └── pinpane-cli/
│       ├── Cargo.toml
│       └── src/
│           └── main.rs
├── tests/
├── examples/
├── benchmarks/
├── scripts/
├── docs/
│   ├── architecture.md
│   ├── development.md
│   ├── limitations.md
│   └── platform-support.md
└── .github/
    ├── workflows/
    ├── ISSUE_TEMPLATE/
    └── PULL_REQUEST_TEMPLATE.md
```

For the first prototype, only core, CLI and one platform crate are necessary. Extract IPC and daemon crates once persistent sessions are implemented.

---

## 6. Core data model

### Window metadata

```rust
pub struct WindowInfo {
    pub id: WindowId,
    pub title: String,
    pub app_name: String,
    pub process_id: u32,
    pub bounds: Rect,
    pub is_minimized: bool,
}
```

Window identifiers are platform-specific and may become invalid when the original window closes.

### Floating session

```rust
pub struct FloatingSession {
    pub id: SessionId,
    pub source: WindowId,
    pub bounds: Rect,
    pub opacity: f32,
    pub mode: FloatingMode,
    pub state: SessionState,
}
```

### Floating modes

```rust
pub enum FloatingMode {
    Preview,
    Interactive,
    ClickThrough,
    Bubble,
}
```

### Session lifecycle

```rust
pub enum SessionState {
    Starting,
    Active,
    Paused,
    Closing,
    Closed,
    Failed,
}
```

### Platform capabilities

```rust
pub struct Capabilities {
    pub window_capture: bool,
    pub mouse_interaction: bool,
    pub keyboard_interaction: bool,
    pub background_interaction: bool,
    pub minimized_capture: bool,
    pub click_through: bool,
}
```

Capabilities must reflect the actual platform, permissions and supported source application behavior.

### Data model corrections [R2]

- **`WindowId`**: an opaque `u64` newtype. Window IDs (`HWND` especially) are reused after a window closes, so a session also stores `process_id` and the app name. It checks them before forwarding input, so input never reaches a different window that got the same ID.
- **Units**: make the unit explicit. Use `Rect<Logical>` for points (macOS) / DIPs (Windows), and `Rect<Physical>` for pixels, or at minimum a doc comment on every field. Mixing the two causes most bugs in §11.1.
- **`FloatingMode`**: click-through and bubble are not input modes. Use `InputMode { Preview, Interactive }`, plus `click_through: bool` and `Presentation { Window, Bubble }`. Preview + click-through is the most common combination, and the original enum cannot express it.
- **Opacity**: validate `0.1..=1.0`. A fully transparent click-through window can be impossible for the user to find and dismiss.
- **`PinpaneError`**: carry context such as `WindowNotFound(WindowId)` and `PermissionDenied(Permission)`, and mark the enum `#[non_exhaustive]`.
- **Session source**: add an optional `crop: Option<Rect<Logical>>` now. Coordinate mapping (§11.1) depends on it, and it is cheap to add early.

---

## 7. Platform abstraction

Define a shared interface for window discovery and session management.

```rust
pub trait PlatformBackend {
    fn list_windows(
        &self,
    ) -> Result<Vec<WindowInfo>, Error>;

    fn focused_window(
        &self,
    ) -> Result<WindowInfo, Error>;

    fn capabilities(
        &self,
        source: WindowId,
    ) -> Result<Capabilities, Error>;

    fn open_session(
        &mut self,
        source: WindowId,
        options: SessionOptions,
    ) -> Result<SessionId, Error>;

    fn close_session(
        &mut self,
        session: SessionId,
    ) -> Result<(), Error>;
}
```

Keep native GPU resources inside their respective platform backends.

Do not require all platform objects to implement Send or Sync. macOS AppKit operations must remain on the appropriate main thread.

The shared core should issue commands to the platform event loop rather than directly manipulating native UI objects from arbitrary threads.

### Command-driven backend [R2]

The trait above with `&mut self` makes it tempting to call AppKit from the IPC thread. Make the threading model the interface instead:

```rust
pub enum Command {
    Open { source: WindowId, options: SessionOptions, reply: Sender<Result<SessionId, Error>> },
    Close { session: SessionId },
    SetBounds { session: SessionId, bounds: Rect<Logical> },
    SetOpacity { session: SessionId, value: f32 },
    // ...
}

pub enum Event {
    SourceClosed(SessionId),
    PermissionRevoked,
    // ...
}

/// Runs the native event loop on the main thread. Never returns until shutdown.
pub fn run(commands: Receiver<Command>, events: Sender<Event>) -> Result<(), Error>;
```

- `list_windows`, `focused_window` and `capabilities` are thread-safe on both OSes and can stay plain functions.
- `focused_window` returns `Result<Option<WindowInfo>, Error>`. Having no focused window is normal, not an error.
- On macOS, wake the AppKit loop for each command with a dispatch to the main queue. On Windows, post a custom `WM_APP` message.
- ScreenCaptureKit delivers frames on its own dispatch queue. Keep one "latest frame" slot per session and present it on the main thread. Do not use a channel of frames.

---

## 8. macOS implementation

### 8.1 Window discovery

Use ScreenCaptureKit shareable content APIs to enumerate capturable windows.

Implementation tasks:

- Retrieve available applications and windows.
- Extract window identifiers and metadata.
- Exclude Pinpane's own windows.
- Filter unsupported or irrelevant windows.
- Detect the focused window using supported Accessibility APIs when authorized.
- **[R2]** For the focused window without Accessibility permission: take the frontmost app from `NSWorkspace.frontmostApplication`, then its top on-screen window from `SCShareableContent`. Accessibility is needed only to pick between several windows of that app.
- **[R2]** Offer `SCContentSharingPicker` (`--pick`). The user picks in system UI, and the picked window needs no Screen Recording permission. It also avoids the repeating permission reminders that macOS 15+ shows apps using broad capture.

### 8.2 Screen capture

Use ScreenCaptureKit.

Implementation tasks:

- Create a content filter for the selected window.
- Configure capture dimensions and frame rate.
- Create and start an SCStream.
- Receive captured sample buffers.
- Extract CVPixelBuffer resources.
- Handle window resizing.
- Handle stream termination.
- Release resources when the session closes.

### 8.3 Native floating window

Create an NSWindow or suitable NSPanel.

Requirements:

- Floating window level.
- Resizable bounds.
- Native dragging.
- Optional borderless appearance.
- Configurable opacity.
- Click-through mode.
- Appropriate behavior across desktop Spaces.

Fullscreen and Spaces behavior must be tested rather than assumed.

**[R2] Starting point:** use a non-activating `NSPanel` (`.nonactivatingPanel`) at `.floating` level with `collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]`, and `hidesOnDeactivate = false`. Run the app with activation policy `.accessory`, so it has no Dock icon and dragging does not steal focus. Use `ignoresMouseEvents = true` for click-through, and `sharingType = .none` to hide the overlay from other apps' capture (F23). Spike E4 confirms this.

### 8.4 Rendering

**[R2]** Start with CALayer display. Move to Metal only if measurements require it.

MVP pipeline:

```text
ScreenCaptureKit
    → CMSampleBuffer
    → CVPixelBuffer (IOSurface-backed)
    → CALayer.contents = IOSurface   (main thread, inside a CATransaction)
    → Native floating window
```

Set `contentsGravity = .resizeAspect` on the layer, and AppKit applies aspect ratio and letterboxing for free. Use `contentsRect` for cropping (F11).

Fallback pipeline, if E3 fails the targets:

```text
CVPixelBuffer → CVMetalTextureCache → Metal texture → CAMetalLayer
```

Avoid CPU readback when possible.

### 8.5 Permissions

Handle:

- Screen Recording permission.
- Accessibility permission for supported interaction features.
- Input Monitoring permission only if required by the chosen input mechanism.

Request permissions only when necessary and provide clear instructions when access is denied.

**[R2] Permission identity. This is critical and must be solved in Phase 0:**

- macOS gives permissions to the *responsible process*. A bare CLI binary launched from Terminal or iTerm uses *the terminal's* permission. A daemon spawned by that CLI inherits the same identity.
- Unsigned or ad-hoc-signed binaries get a new code identity on every rebuild, so permission silently resets during development.
- **Decision:** ship the daemon as `Pinpane.app` with a fixed bundle ID, signed with a stable certificate. A free Apple Development certificate or a self-signed code-signing certificate works for development. The CLI is a thin client that starts the app with `open -a` / LaunchServices, or through a launchd agent, and talks to it over IPC. Notarization ($99/year Developer ID) is needed only for public distribution.
- `pinpane doctor` reports the permission state from `CGPreflightScreenCaptureAccess()` and `AXIsProcessTrusted()` for the *daemon*, not the CLI.

### 8.6 Compatibility

Initial target: macOS 14 or newer (`SCContentSharingPicker` and the current `SCStream` APIs need 14).

Support older versions only after validating API availability and maintenance costs.

---

## 9. Windows implementation

### 9.1 Window discovery

Use supported Win32 APIs.

Implementation tasks:

- Enumerate top-level windows.
- Retrieve window titles.
- Retrieve process identifiers.
- Retrieve window bounds.
- Filter invisible and unsupported windows.
- Detect the foreground window.
- Exclude Pinpane's own windows.
- **[R2]** Filter the way Alt-Tab does: visible, not cloaked (`DwmGetWindowAttribute(DWMWA_CLOAKED)`, which hides suspended UWP windows and windows on other virtual desktops), no `WS_EX_TOOLWINDOW`, and not owned by another window.

### 9.2 Screen capture

**[R2] MVP: no capture.** Register a DWM thumbnail (`DwmRegisterThumbnail(dest_hwnd, source_hwnd)`) and update it with `DwmUpdateThumbnailProperties`: `rcDestination` for size, `rcSource` for cropping, `opacity`, `fSourceClientAreaOnly`. The DWM compositor does the rest. Limits: no pixel access, and a minimized source shows no live content. Both are acceptable for P0.

The WGC path below is needed only for features that require pixels.

Use Windows Graphics Capture.

Implementation tasks:

- Initialize graphics capture.
- Create a capture item for the selected window.
- Initialize the Direct3D device.
- Create a capture frame pool.
- Start the capture session.
- Receive GPU-backed frames.
- Handle source window resizing.
- Handle capture item closure.
- **[R2]** WGC draws a yellow capture border by default. Remove it with `IsBorderRequired = false`, after requesting `GraphicsCaptureAccess` (Windows 11).

### 9.3 Native floating window

**[R2] Starting point:** `WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE` (top-most, no taskbar button, never steals focus). Add `WS_EX_LAYERED | WS_EX_TRANSPARENT` for click-through. Call `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)` to hide the overlay from screen capture (F23). Declare `PerMonitorV2` DPI awareness in the manifest.

Create a native Win32 window.

Requirements:

- Always-on-top behavior.
- Resizable window.
- Native drag handling.
- Configurable opacity.
- Optional non-activating preview behavior.
- Click-through mode.
- Per-monitor DPI awareness.

### 9.4 Rendering

Use Direct3D 11.

Pipeline:

```text
Windows Graphics Capture
    → Direct3D texture
    → GPU rendering
    → Swap chain / composition
    → Floating window
```

Handle graphics device loss and recreation.

### 9.5 Compatibility

Initial target: Windows 11.

Windows 10 compatibility may be added after validating the required capture APIs and supported operating system builds.

---

## 10. Capture and rendering engine

### Capture requirements

- Default frame rate: 30 FPS.
- Optional frame rate: 15 or 60 FPS.
- Preserve source aspect ratio by default.
- Handle changing source dimensions.
- Avoid capturing Pinpane's own overlays.
- Stop capture when the source closes.
- Reduce unnecessary processing when the overlay is hidden.

### Frame scheduling

Use a bounded latest-frame strategy.

Do not queue an unlimited number of captured frames. When rendering falls behind, discard stale frames instead of increasing latency.

### Resource management

Each session owns:

- Capture resources.
- Native window resources.
- Rendering resources.
- Event registrations.
- Session state.

Release all resources when the session terminates.

---

## 11. Interactive mode

Interactive mode is the most technically uncertain feature.

### 11.1 Coordinate mapping

Convert pointer positions inside the floating window into corresponding source-window coordinates.

Account for:

- Floating window dimensions.
- Source content dimensions.
- Cropping.
- Letterboxing.
- Display scaling.
- Multiple monitors.
- macOS points versus pixels.
- Windows DPI scaling.

### 11.2 Interaction strategies

Evaluate three approaches:

**Strategy A — Preview only**

Display live application content without forwarding input.

This is the guaranteed fallback mode.

**Strategy B — Focus and interact**

Activate the original application when the user requests interaction.

This provides a reliable fallback but may interrupt the current workflow.

**Strategy C — Supported background interaction**

Investigate native event and accessibility mechanisms for interacting with the source application while preserving the floating experience.

Support will vary by application and operating system.

**[R2] Known starting points (to confirm in spike E5):**

| OS | Mechanism | Expected reality |
|---|---|---|
| macOS | `CGEventPostToPid` | Keyboard often works. Mouse clicks are frequently ignored by apps whose window is not key. Varies by app |
| macOS | `AXUIElementPerformAction` (AXPress, AXScroll…) | Reliable for standard controls; useless for web content, canvases and games |
| Windows | `PostMessage(WM_LBUTTONDOWN/WM_MOUSEWHEEL…)` to the source HWND | Works for many classic Win32 apps. Fails for Chromium, Electron, UWP and DirectX apps |
| Windows | UI Automation patterns (Invoke, Scroll) | Like AX: good for controls, not content |
| Both | Elevated or higher-integrity sources (UIPI) / secure input fields | Blocked by design. Report it, never work around it |

Never use private APIs (e.g. SkyLight event posting) in a release build. They break between OS versions and block notarization.

**Strategy D — Swap on interact [R2] (experiment)**

When the user clicks the overlay in interactive mode, raise the real source window at the overlay's position and size, and hide the overlay. When the source loses focus, restore the source's original frame and show the overlay again. Interaction is then 100% native, with no input forwarding. The cost: the source window is moved temporarily, which must be restored exactly. Needs Accessibility permission on macOS to move another app's window.

### 11.3 Restrictions

- Do not bypass OS permissions.
- Do not bypass elevated-process restrictions.
- Do not attempt to capture protected content.
- Do not globally record keyboard input.
- Do not forward input to unrelated applications.
- Disable input forwarding when the source becomes invalid.
- Prevent feedback loops involving Pinpane's own windows.

### 11.4 Acceptance criteria

Interactive mode is considered successful only when tested applications receive the intended interaction reliably and the user understands any focus changes.

Do not advertise universal background interaction unless it has been demonstrated.

---

## 12. CLI specification

```bash
# Start background process
pinpane start

# Stop background process
pinpane stop

# List capturable windows
pinpane list

# Machine-readable window list
pinpane list --json

# Float focused window
pinpane open --focused

# Float a specific window
pinpane open --window-id 1234

# Configure initial dimensions
pinpane open --focused \
  --width 400 --height 300

# Open in preview mode
pinpane open --focused --mode preview

# Request interactive mode
pinpane open --focused --mode interactive

# List floating sessions
pinpane sessions

# Resize a session
pinpane resize 1 --width 500 --height 350

# Move a session
pinpane move 1 --x 100 --y 200

# Change opacity
pinpane opacity 1 --value 0.8

# Enable click-through
pinpane click-through 1 --enable

# Minimize to bubble
pinpane minimize 1

# Restore floating window
pinpane restore 1

# Pause capture
pinpane pause 1

# Resume capture
pinpane resume 1

# Close a session
pinpane close 1

# Close all sessions
pinpane close --all

# Check system capabilities
pinpane doctor

# Display configuration
pinpane config show

# Display version
pinpane --version
```

These commands define the intended public interface and are not implemented yet.

Unsupported commands or modes must return clear errors.

**[R2] Additions:**

```bash
# Select by app or title (first match; error if ambiguous unless --first)
pinpane open --app Safari
pinpane open --title "build log" --first

# Pick with the system picker (macOS) or click-to-select (Windows)
pinpane open --pick

# Crop to a region of the source (source points / DIPs)
pinpane open --focused --crop 0,0,800,450

# Hide the overlay from screenshots and screen sharing
pinpane open --focused --hide-from-capture

# Emergency stop: close every session and stop capture
pinpane panic

# Shell completions
pinpane completions zsh > ~/.zfunc/_pinpane
```

- Every command that prints data supports `--json`.
- Session commands accept the session ID or `--last`. Most users have one session.
- **Exit codes:** `0` ok, `1` generic error, `2` usage error (clap), `3` permission denied, `4` window or session not found, `5` daemon unreachable. Scripts depend on these, so document them and never change them.

---

## 13. Background process and IPC

A persistent background process allows floating windows to remain active after the CLI exits.

### macOS transport

Unix domain socket inside a private user-owned directory.

### Windows transport

Named pipe restricted to the current user.

### Protocol

Use versioned, length-prefixed JSON messages initially.

**[R2]** Use newline-delimited JSON (one JSON object per line) instead. It is equally simple and you can debug it by hand with `socat - UNIX-CONNECT:<path>`. Use the `interprocess` crate so both OSes share one code path. On macOS, put the socket in the per-user `$TMPDIR` with mode `0600` and check the peer UID with `getpeereid`. On Windows, give the pipe a DACL for the current user SID only and set `PIPE_REJECT_REMOTE_CLIENTS`.

**[R2]** On macOS the daemon is the signed `Pinpane.app` from §8.5, not a forked copy of the CLI. On Windows the daemon can be the same executable as the CLI, run with a hidden `--daemon` flag.

Example request:

```json
{
  "version": 1,
  "request_id": "req-001",
  "command": "open",
  "params": {
    "window_id": "1234",
    "width": 400,
    "height": 300,
    "mode": "preview"
  }
}
```

Example response:

```json
{
  "version": 1,
  "request_id": "req-001",
  "success": true,
  "data": {
    "session_id": "1"
  }
}
```

### Requirements

- Single background instance per user session.
- Automatic startup when needed.
- Graceful shutdown.
- Protocol version validation.
- Request size limits.
- Request timeouts.
- Current-user access restrictions.
- No network listener.
- No arbitrary shell command execution.

---

## 14. Configuration

Use TOML.

```toml
[general]
max_sessions = 4
restore_sessions = false

[capture]
fps = 30
pause_when_hidden = true

[window]
width = 400
height = 300
opacity = 1.0
always_on_top = true
preserve_aspect_ratio = true
snap_to_edge = true

[input]
mode = "preview"

[shortcuts]
float_focused = "Super+Shift+F"
hide_all = "Super+Shift+H"
close_floating = "Super+Shift+X"

[logging]
level = "info"
```

The shortcuts are proposed defaults. Detect registration failures and allow users to customize them.

### Configuration locations

macOS:

```text
~/Library/Application Support/Pinpane/
```

Windows:

```text
%APPDATA%\Pinpane\
```

Validate all configuration values before applying them.

---

## 15. Floating bubble mode

When minimized:

- Hide the full floating window.
- Display a compact native bubble.
- Optionally display the source application icon.
- Snap the bubble to the nearest screen edge.
- Restore the floating window when selected.
- Pause capture when a live preview is unnecessary.
- Preserve the previous floating window position and dimensions.

The bubble must not permanently obstruct the desktop or become impossible to dismiss.

---

## 16. Error handling

Define typed errors for common failures.

```rust
pub enum PinpaneError {
    PermissionDenied,
    WindowNotFound,
    WindowClosed,
    CaptureUnavailable,
    CaptureFailed,
    RendererFailed,
    UnsupportedPlatform,
    UnsupportedOperation,
    InvalidConfiguration,
    IpcFailed,
}
```

Requirements:

- Return meaningful CLI messages.
- Avoid panicking during normal operation.
- Handle source application crashes.
- Handle display disconnection.
- Handle capture interruption.
- Handle GPU device loss.
- Handle sleep and wake.
- Clean up failed sessions.
- Avoid logging captured content.

---

## 17. Performance targets

These are initial engineering targets, not measured results.

| Metric | Target |
|---|---|
| Default capture rate | 30 FPS |
| Maximum optional capture rate | 60 FPS |
| Capture-to-display latency | Under 100 ms |
| Idle CPU usage | Under 1% |
| Active CPU usage | Under 5% in reference test |
| Idle process memory | Under 50 MB |
| Active process memory | Under 150 MB for one reference session |
| Floating window startup | Under 1 second after initialization |
| Frame queue | Bounded, preferably latest frame only |

Benchmark using a documented hardware configuration and a 1280×720 source window.

Report CPU, GPU and graphics memory usage separately where possible.

Optimize based on measured bottlenecks rather than treating these targets as release guarantees.

---

## 18. Security and privacy

- No telemetry by default.
- No internet connection required.
- No cloud processing.
- No captured frame persistence.
- No screenshot history.
- No keystroke logging.
- No administrator privileges by default.
- Request only necessary permissions.
- Restrict IPC to the current user.
- Exclude sensitive window titles from normal logs where practical.
- Clearly indicate when capture is active.
- Provide an immediate stop-capture command.
- Respect protected and restricted content.

Document security limitations in SECURITY.md.

---

## 19. Testing strategy

### Unit tests

Test:

- Coordinate transformations.
- Aspect ratio calculations.
- Cropping.
- Configuration parsing.
- Session state transitions.
- IPC serialization.
- Capability handling.
- Error handling.

### Integration tests

Test:

- Window discovery.
- Capture initialization.
- Floating window creation.
- Session lifecycle.
- IPC communication.
- Resource cleanup.
- Multiple sessions.

### Manual platform tests

Test applications including:

- Web browsers.
- VS Code.
- Terminal applications.
- Text editors.
- Calculator.
- Chat applications.
- Video players with unprotected content.

### Edge cases

- Source window closes.
- Source window is minimized.
- Source window is obscured.
- Source window changes dimensions.
- Monitor is disconnected.
- Display scaling changes.
- Computer enters sleep mode.
- Screen permissions are revoked.
- Multiple floating sessions are active.
- Original application enters fullscreen.
- Protected content is encountered.
- User switches virtual desktops.

Maintain a compatibility matrix for each tested platform and application.

### Additions [R2]

- **Latency fixture:** build a tiny test app that shows a large running millisecond clock. Float it, then take a screenshot that includes both the source and the overlay: the difference between the two clocks is the capture-to-display latency. This is how §17's "under 100 ms" gets measured, instead of guessed.
- **Property tests:** check that floating→source→floating coordinate mapping round-trips within 1 px, for any size, crop and scale factor (`proptest`).
- **Leak test:** open and close 500 sessions in a loop through IPC. Process memory and handle/port counts must return to baseline.
- **CI reality:** hosted macOS runners cannot grant Screen Recording permission. Mark capture tests `#[ignore]` and run them locally with `cargo test -- --ignored` before each release.

---

## 20. CI/CD

Use GitHub Actions.

### Continuous integration

Run on every pull request:

```bash
cargo fmt --all -- --check

cargo clippy --workspace \
  --all-targets -- -D warnings

cargo test --workspace

cargo build --workspace --release
```

Use separate macOS and Windows build jobs.

Platform-specific dependencies must be conditionally compiled.

Add dependency auditing and license checks. **[R2]** Use `cargo-deny`, which does both in one tool.

GUI capture tests requiring an interactive desktop should run on suitable test machines rather than relying exclusively on hosted CI runners.

### Release automation

Build release artifacts for:

- macOS ARM64.
- macOS x86_64, if supported.
- Windows x86_64.
- Windows ARM64 in a later release.

Publish:

- Executables or application bundles.
- Installation instructions.
- SHA-256 checksums.
- Changelog.
- Known limitations.

macOS signing, notarization and stable application identity should be evaluated for permission handling and distribution.

Windows code signing can be added when practical.

**[R2] Distribution channels:** Homebrew cask (macOS), winget and Scoop (Windows), plus `cargo install` for the CLI only. Unsigned Windows binaries trigger SmartScreen warnings. Document this until signing is in place (Azure Trusted Signing is the cheapest option).

---

## 21. Development roadmap

### Phase 0 — Research and feasibility

Estimated duration: 1–2 weeks.

Tasks:

- Select the first operating system.
- Create the Rust workspace.
- Investigate native capture APIs.
- Test capture of obscured windows.
- Test minimized-window behavior.
- Create a basic native overlay.
- Investigate input interaction.
- Document platform limitations.

Deliverable:

A technical feasibility report and minimal working prototype.

**[R2] First OS: macOS.** It is the development machine, and it is the harder platform (permissions, threading, no thumbnail API). Windows with DWM thumbnails is much simpler once the core exists.

**[R2] Spikes with exit criteria.** Each spike is a throwaway binary in `examples/`. Record the result in `docs/feasibility.md`.

| # | Spike | Pass when | If it fails |
|---|---|---|---|
| E1 | SCK window capture at 30 FPS, source behind other windows | Live frames, under 5% CPU | Project premise fails on macOS. Stop and reassess |
| E2 | Source minimized / on another Space / fullscreen | Behavior documented (minimized is expected to stop) | Document; pause the session automatically |
| E3 | IOSurface → `CALayer.contents` display | Smooth 30 FPS, under 100 ms (latency fixture) | Use the Metal path in §8.4 |
| E4 | `NSPanel` stays on top across Spaces and above fullscreen apps, and dragging does not steal focus | All three hold | Document which cases fail |
| E5 | Input forwarding: `CGEventPostToPid` click and scroll into Safari, Terminal and VS Code while unfocused | Reliable in at least 2 of 3 | Interactive mode = Strategy B/D only; F12/F13 → P2 |
| E6 | Signed `.app` keeps Screen Recording permission across 3 rebuilds; the CLI talks to it | Permission persists | Fix signing before any other phase |
| E7 | `SCContentSharingPicker` returns a usable filter with no TCC permission granted | Works | `--pick` requires permission like other commands |
| E8 | Accessibility actions (raise, press, scroll) on a background source | Native apps respond without losing focus | Interactive mode = jump to source only |

Phase 0 is done when E1, E3, E4 and E6 pass. E5 decides the scope of Phase 5.

### Phase 1 — Capture prototype

Estimated duration: 1–2 weeks.

Tasks:

- Implement window discovery.
- Implement source selection.
- Capture a selected window.
- Render live frames.
- Measure CPU and memory usage.
- Handle capture termination.

Deliverable:

A working live preview of another application.

### Phase 2 — Floating window MVP

Estimated duration: 1–2 weeks.

Tasks:

- Implement always-on-top behavior.
- Implement drag and resize.
- Preserve aspect ratio.
- Implement session lifecycle.
- Add basic CLI commands.
- Handle source closure.

Deliverable:

Pinpane v0.1.0 — single-platform preview MVP.

### Phase 3 — Background service

Estimated duration: 1–2 weeks.

Tasks:

- Implement persistent background process.
- Implement local IPC.
- Implement session management.
- Implement configuration.
- Implement global shortcuts.
- Implement graceful shutdown.

Deliverable:

Pinpane v0.2.0 — persistent desktop utility.

### Phase 4 — Android-like features

Estimated duration: 2–3 weeks.

Tasks:

- Implement opacity control.
- Implement click-through mode.
- Implement cropping.
- Implement edge snapping.
- Implement floating bubble.
- Implement multiple floating sessions.

Deliverable:

Pinpane v0.3.0 — enhanced floating experience.

### Phase 5 — Interactive mode

Estimated duration: 2–4+ weeks.

Tasks:

- Implement coordinate mapping.
- Implement supported pointer interaction.
- Implement supported keyboard interaction.
- Handle focus transitions.
- Implement capability detection.
- Test application compatibility.
- Provide fallback preview mode.

Deliverable:

Pinpane v0.4.0 — experimental interactive mode.

Feasibility experiments for this phase must begin in Phase 0.

### Phase 6 — Second operating system

Estimated duration: 3–5 weeks.

Tasks:

- Implement the second platform backend.
- Implement native capture.
- Implement native rendering.
- Implement overlay management.
- Implement shortcuts.
- Implement supported interaction.
- Run platform-specific tests.

Deliverable:

Pinpane v0.5.0 — cross-platform preview release.

### Phase 7 — Stabilization

Estimated duration: 2–3 weeks.

Tasks:

- Fix resource leaks.
- Improve performance.
- Improve error handling.
- Expand automated tests.
- Complete documentation.
- Package release artifacts.
- Publish compatibility information.

Deliverable:

Pinpane v1.0.0 — stable release for the documented supported feature set.

**[R2] Schedule reality check.** The phases add up to 13–24 weeks of full-time work. For a solo developer who is also learning Rust and two native UI stacks, plan for about 2× that. Two ways to keep momentum:

- Release **v0.1.0 at the end of Phase 2** even if it is rough. A floating preview that works is already useful (see the use cases in §1).
- Consider moving Phase 6 (Windows) before Phase 5 (interactive mode). Windows with DWM thumbnails is low-risk and doubles the potential users. Interactive mode is high-risk and may produce little.

---

## 22. Open-source management

### Repository requirements

- README.md
- CONTRIBUTING.md
- SECURITY.md
- CODE_OF_CONDUCT.md
- CHANGELOG.md
- License files
- Issue templates
- Pull request templates
- Architecture documentation
- Platform compatibility documentation

### Branch strategy

- main: stable development branch.
- feat/*: new features.
- fix/*: bug fixes.
- refactor/*: internal improvements.
- docs/*: documentation.

### Commit convention

```text
feat: implement native window discovery
fix: release capture resources on close
refactor: separate platform backend
docs: document macOS permissions
test: add coordinate mapping tests
perf: reduce frame copying
```

### Issue labels

- enhancement
- bug
- macos
- windows
- capture
- rendering
- input
- performance
- documentation
- good first issue
- help wanted
- blocked

---

## 23. Risk assessment

| Risk | Severity | Mitigation |
|---|---|---|
| Background input interaction unavailable | Critical | Capability detection and fallback modes |
| Minimized window capture stops | High | Document limitations and pause capture |
| Platform API differences | High | Separate native backends |
| High GPU or memory usage | High | GPU-native rendering and bounded buffers |
| macOS permission restrictions | High | Permission diagnostics and documentation |
| Focus stealing | High | Non-activating preview and explicit interaction |
| Protected content unavailable | Expected | Respect platform restrictions |
| Resource leaks | High | Ownership-based cleanup and lifecycle tests |
| Multi-monitor scaling issues | Medium | Platform-aware coordinate mapping |
| Distribution signing costs | Medium | Document manual installation and evaluate signing |
| Excessive project complexity | High | Deliver incremental releases |
| **[R2]** Product name conflict: "OmniPeek" (old repo name) is an established commercial network analyzer by LiveAction. Renamed to "Pinpane"; trademark search still pending | High | Pick one name and check trademarks, crates.io, Homebrew and winget availability before the first public release |
| **[R2]** macOS permission bound to the wrong identity or reset on rebuild | High | Signed `.app` daemon from Phase 0 (§8.5, spike E6) |
| **[R2]** macOS 15+ repeating Screen Recording reminders annoy users | Medium | Prefer `SCContentSharingPicker`; document the prompt |
| **[R2]** Window ID reused by a different window | Medium | Validate PID and app before any input forwarding (§6) |
| **[R2]** Solo-maintainer burnout / scope creep | High | Ship v0.1 early; keep §25 items out; label "help wanted" issues |
| **[R2]** Users expect DRM video (Netflix etc.) to float | Expected | Shows black by design; state it in the README FAQ |

---

## 24. MVP definition of done

The first MVP is complete when:

- Users can install and run Pinpane.
- Users can list supported application windows.
- Users can select a source window through the CLI.
- The source is displayed in a live floating window.
- The floating window remains above normal application windows.
- Users can drag and resize it.
- Aspect ratio is preserved.
- Closing the source terminates or safely pauses the session.
- Capture resources are released correctly.
- No separate graphical frontend is required.
- Installation and usage are documented.
- Known platform limitations are documented.

Interactive mode is not required for the preview MVP, but its feasibility must be investigated before committing to the complete product vision.

---

## 25. Future opportunities

After the stable release:

- Linux support.
- Native system tray or menu bar controls.
- Plugin architecture.
- Advanced window layouts.
- Workspace profiles.
- Application-specific floating presets.
- Optional scripting API.
- Package manager distribution.
- Automatic update support.
- Additional accessibility features.

Keep these features outside the initial implementation scope.
---

## 26. Current repository state and immediate next steps [R2]

Repository status as of 2026-12-23 (after the first session):

| Item | State |
|---|---|
| Name | **Pinpane** chosen. Free on crates.io, Homebrew and GitHub (exact name) on 2026-12-23; formal trademark search not done |
| Workspace | `crates/*`, `resolver = "3"`, crate on edition 2024 |
| `crates/pinpane-core` | `window.rs` (types: `WindowId`, `Rect`, `WindowInfo`, `Error`) and `macos.rs` (`list_windows()` via `SCShareableContent`) |
| `pinpane` binary (spike CLI) | `pinpane` lists windows, `capture <ID>` measures capture, `float <ID>` shows a live floating window. Prints the window list. Exits with code 3 and a clear message when Screen Recording permission is missing |
| Git | Branch `main` |
| Repo folder | Still named `omnipeek-core` on disk; rename it when convenient |

### Next 10 steps (in order)

1. ~~Decide the product name (§23) and rename the crates.~~ Done: Pinpane.
2. ~~Rename the branch to `main` and make the first commit.~~ Done.
3. ~~Add `objc2`, `objc2-foundation` and `objc2-screen-capture-kit` under `[target.'cfg(target_os = "macos")'.dependencies]`.~~ Done.
4. ~~In `pinpane-detect`, list windows through `SCShareableContent`.~~ Done. Run it from a terminal that has Screen Recording permission to see output.
5. ~~Wrap the binary in a minimal `.app` bundle (Info.plist + codesign script in `scripts/`)~~ Done: `scripts/bundle-macos.sh`. Spike E6 passed (see `docs/feasibility.md`).
6. ~~Spike E1: capture one window, print the FPS and frame size to stdout.~~ Done: 29.3 FPS, 1.8% CPU (see `docs/feasibility.md`).
7. ~~Spike E3 + E4: show the frames in an `NSPanel` through a CALayer.~~ Done: `pinpane float <ID>`; all visual checks passed. **Phase 0 exit criteria met.**
8. ~~Spike E5: input forwarding experiment.~~ Done: mouse ❌, keyboard ✅ (see `docs/feasibility.md`). F12 → P2 (Strategy B/D), F13 stays P1 experimental.
9. ~~Write `geometry.rs`~~ Started: aspect fit with tests. Crop and coordinate mapping come with the features that need them.
10. ~~Phase 0 review: update this plan's priorities using the spike results.~~ Done (F12 → P2).

### Phase 1–2 progress (v0.1.0)

- ✅ `pinpane-cli` crate with clap: `list [--json] [--all]`, `open --window-id|--app|--title [--first] [--width --height]`, `doctor`, hidden `debug capture|poke`. Exit codes 0/1/2/3/4 as in §12.
- ✅ Started from a terminal, the CLI relaunches itself through `Pinpane.app` so permissions belong to Pinpane, and passes output and exit code back. Replaced by the daemon in Phase 3 (removed in v0.2.0).
- ✅ Window selection searches the current desktop first, then all desktops (for fullscreen terminals).
- ✅ The floating window closes with a message when the source window closes (`Error::WindowClosed`).
- ✅ v0.1.0 release files: `LICENSE-MIT`, `LICENSE-APACHE`, `CHANGELOG.md`, `.github/workflows/ci.yml`, tag `v0.1.0`.

### Phase 3 progress (v0.2.0, 2026-12-23)

- ✅ Background process: `Pinpane.app daemon`, started on demand by the CLI through `open -n -g`. One per user (`flock` on `pinpane.lock`, which also holds its pid).
- ✅ IPC: Unix socket `pinpane.sock` in the per-user temp folder (`confstr(_CS_DARWIN_USER_TEMP_DIR)`), mode `0600`, peer UID checked with `getpeereid`. One JSON request line and one reply line per connection; errors travel as the serialized `Error`, so exit codes survive. Protocol version checked on both sides; 1 MiB line limit; read timeouts.
- ✅ Commands over IPC: `list`, `open` (returns a session ID), `sessions`, `close <ID>|--all`, `doctor`, `start`, `stop`. `panic` kills the daemon by pid without IPC.
- ✅ Graceful shutdown: `stop` and the menu bar's "Quit Pinpane" remove the socket and quit; a stale socket after a crash is replaced on the next start.
- ✅ Kill switch (F24): menu bar item ("Close All Floating Windows", "Quit Pinpane") and hotkey ⌃⌥⌘X. ⌃⌥⌘F floats the front window (F07). Hotkeys use Carbon `RegisterEventHotKey`; `doctor` reports registration failures.
- ✅ Exit code `5` (daemon unreachable) added; `4` also covers unknown sessions.
- ⏸ Configuration (§14): deliberately skipped until a second setting needs it; hotkeys are fixed (the §14 `Super+Shift+…` defaults would steal common app shortcuts).
- Deviations from §13: std `UnixListener` instead of the `interprocess` crate (Windows gets its own pipe code in Phase 6); no `request_id`, as each connection carries one request.
- Fact: ScreenCaptureKit's window list is not in z-order; `front_window()` orders by `CGWindowListCopyWindowInfo`.

### Phase 4 progress (v0.3.0, 2026-12-23)

- ✅ Opacity and click-through (F09): `pinpane set <ID> --opacity 0.1–1 --click-through on|off`, also on `open`. Ways out of click-through: `set`, `close`, ⌃⌥⌘X, the menu.
- ✅ Crop: `--crop X,Y,W,H|off` in points from the window's top-left; ScreenCaptureKit `sourceRect` via `updateConfiguration`, so no restart. The floating window takes the crop's shape.
- ✅ Edge snapping (F15): dropped within 20 points of a screen edge or corner, the window moves flush to it (`NSWindowDidMoveNotification`; it fired cleanly, no jitter).
- ✅ Bubble (F14, §15): the yellow button or `--bubble on|off` shrinks the window to the app's icon, docked to the nearer side, draggable; a click restores it where it was. Capture pauses meanwhile (`stopCapture` / `startCapture` on the same stream); if the source is gone on restore, the session ends.
- ✅ Multiple sessions: done in Phase 3.
- ✅ `pinpane list` says how many windows are on other desktops.
- Not done: the crop does not follow a source window resized later; snapping and bubble settings are fixed (no config); `sessions` shows only the bubble state, not opacity, click-through or crop.

### Phase 5 progress (v0.4.0, 2026-12-23)

Spike E8 (`docs/feasibility.md`) replaced mouse forwarding with Accessibility actions.

- ✅ Jump to source (F12, Strategy D, minus moving the window): double-click the picture → `AXRaise` + `AXFrontmost`; works across desktops.
- ✅ Scroll-through: scrolling over the picture sets the source scroll bar's `AXValue`, on a per-panel thread. Native apps only; not web pages, Chrome or Electron, and not sources on a hidden desktop (`AXWindows` lists only windows on desktops being shown).
- ✅ Closed-source check: capture callbacks plus Accessibility tell a closed source from a minimized one (ScreenCaptureKit keeps capturing a closed window while its app runs).
- ✅ Press through the picture (after v0.4.0): ⌘-click runs `AXPress` on the source element under the point (same tree walk and thread as scrolling); beeps when nothing is pressable. Native apps only. ⌘ keeps plain click-drag (move) and double-click (jump) as they were.

### Video mode and menus (v0.5.0, 2026-12-24)

Video mode: E10 done (`docs/feasibility.md`): browsers stop drawing a hidden video window after ~2 minutes; Chromium can be kept drawing with launch switches, Safari cannot. Decided: Chromium-first, `pinpane doctor` warns about the missing launch switch. E11 done: Apple Events JavaScript reads and controls `<video>` (play/pause, seek, speed, volume, position) in 0.2 s per call, after a one-time Automation prompt and the browser's "Allow JavaScript from Apple Events" setting; unmuted play needs page interaction first. E12 done: DRM video (Widevine) is captured as black, so streaming services can't float; detect `video.mediaKeys` and say so. `pinpane open --video` done: crops to the largest visible `<video>` once at open (`video.rs`). Hover media bar done: ⏪10 ▶/⏸ 10⏩ mute + time, shown while the pointer is over the window; a per-session thread re-reads the page once a second and moves the crop, through one long-lived `osascript` (JavaScript for Automation, one request per line) per session: ~0.7% of a core, down from ~6% with an `osascript` launch per call (`NSAppleScript` is main-thread only, so not used). Brave confirmed to keep drawing with `--disable-backgrounding-occluded-windows`. `pinpane media <ID> toggle|back|forward|mute` and hotkeys ⌃⌥⌘Space / ⌃⌥⌘← / ⌃⌥⌘→ (newest `--video` session) done; they press the media bar's buttons, so the reply comes before the page acts. Menu bar menu done (rebuilt on open: Float Window / Float Video, per-session controls, Status); a richer menu bar instead of a separate settings app (non-goal). Interactive CLI done: bare `pinpane` in a terminal opens a Mole-style menu (`dialoguer`, `tui.rs`; scripts still get help + exit 2), `pinpane open <words>`, `pinpane video <words>`, optional session IDs. Tab switch handled: the video page carries a mark; when the active tab lacks it, the floating window shows a notice and media actions are skipped. Spike E13: Pinpane can start the browser's Picture in Picture (one background key press grants the gesture) and float the PiP window, which survives tab switches; floating-level titled windows are now listed. Float Video now uses PiP by default (`--no-pip` = crop): Pinpane presses one background key, requests PiP in the video's tab, confirms it through the page (the browser reuses a hidden PiP window), and floats the PiP window; the bridge addresses the tab by the browser's window/tab ids. Next: `--pick` (F22) and shell completions. Site-key fallback skipped (only helps manual crops). Phase 6 (Windows) after that. Optional open items: E2, E7, the E1 occluded-window check, daemon logging (it logs nothing yet).

### Next step

**Current plan (2026-12-28): [implementation-plan.md](implementation-plan.md), v0.11 and v0.12.** History up to v0.10.0:

Step 3: `--pick` with the macOS window picker (F22) built for the CLI, the menu bar and the terminal menu: the picked window's ID (`SCContentFilter.includedWindows`, macOS 15.2+) goes through the normal open path, so Screen Recording permission is still needed (permission-free capture through the picker's filter = spike E7, deferred). `pinpane completions <shell>` done (`clap_complete`). Step 3 complete, released as v0.6.0. Next: Phase 6 (Windows), or spike E7 (permission-free capture through the picker). Phase 6 (Windows) after that. E1 covered-window check (2026-12-24): a Chrome window fully covered on the visible desktop captures at ~11 FPS with stalls of up to 7 s although Chrome keeps drawing; on another desktop, covered or not, ~30 FPS. A covered QuickTime window on the visible desktop keeps ~25–30 FPS, so the drop is Chrome's (it stops presenting to occluded windows), not macOS's. Optional open items: E2. Daemon logging done (`$TMPDIR/pinpane-daemon.log`). E7 pass (2026-12-25): a window picked in the system picker captures at ~26 FPS with Screen Recording permission reset, through the picker's filter (`pinpane debug pick-capture`); only picked windows, everything that lists or finds windows still needs permission. `--pick` / Pick a Window… now float without permission (picker's window and filter go to the panel and capture; user-tested 2026-12-25). Double-click / ⌘-click / scroll find the source's current position through the window server (no permission needed), so they work on picked windows without permission too. Released as v0.7.0. E2 done (2026-12-25): minimized sources freeze and the session survives; resized/fullscreen sources were stuck at the old capture size, now followed (whole-window mode). Released as v0.7.1 with the permission-free double-click fix. F17 saved settings done (`config.rs`): `config.toml` with `[window] width/height/opacity` and `[video] pip`, read at every open, flags win, unknown keys and bad values fail the open; `pinpane config`. Not built from §14: hotkeys, fps, max sessions, restore (F19), log level. F20 right-click menu done: right-click / ⌃-click on the picture shows the session's menu-bar submenu (`session_menu`). F19 session restore done (`restore.rs`): `sessions.json` saved every 2 s on change; user-closed windows leave it, windows whose source closed stay (logout order); `[general] restore = true` reopens by app + title (or the app's only window), retrying 2 min; video windows skipped; `pinpane login on|off` writes a LaunchAgent running `/usr/bin/open -g Pinpane.app --args daemon`. Released as v0.8.0 (F17, F20, F19). F25 fade on hover done, opt-in per window (menu, `--fade`, config `fade`): 15% opacity while the pointer is inside (polled every 0.15 s like the media bar); not on video windows. F26 screen regions done: `--region X,Y,W,H` or drag-select (`selector.rs`, a dimmed key panel over the screen under the pointer); display capture with `sourceRect` (`capture::start_region`; displays come only from the on-screen `SCShareableContent`); no source-window checks, crop refused, restored by rectangle. All Mac features in §4 are now built; released as v0.9.0. Phase 6 (Windows) is on hold: no Windows PC to test on. Phase 7 started with a whole-repo audit; its 10 findings are fixed (v0.9.1). Then README rewrite, app icon, release zip (`bundle-macos.sh --release`, not notarized: no Developer ID) and `docs/compatibility.md`, released as v0.10.0. Next: GitHub repo, CI, GitHub Release.
