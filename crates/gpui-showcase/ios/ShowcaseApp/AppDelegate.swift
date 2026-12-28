import UIKit

@main
class AppDelegate: UIResponder, UIApplicationDelegate {

    var window: UIWindow?
    private var displayLink: CADisplayLink?

    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]?
    ) -> Bool {
        // Launch the GPUI app. On iOS the run loop is managed by
        // UIApplicationMain, so this returns after registering GPUI's app
        // callback and opening the showcase window.
        showcase_ios_start()

        displayLink = CADisplayLink(target: self, selector: #selector(renderFrame))
        displayLink?.add(to: .main, forMode: .common)

        return true
    }

    @objc private func renderFrame() {
        // Gate on an active GPUI window; `gpui_ios_request_current_frame()`
        // checks `TEXT_INPUT_DIRTY`, `forced_frame_pending`, and `needs_render`
        // in O(1) and returns immediately when idle so foreground ticks do
        // not pump GPUI or Metal without dirty state.
        guard gpui_ios_get_window() != nil else { return }
        gpui_ios_request_current_frame()
    }

    func setDisplayLinkPaused(_ paused: Bool) {
        displayLink?.isPaused = paused
    }

    // MARK: - Lifecycle forwarding

    func applicationWillEnterForeground(_ application: UIApplication) {
        setDisplayLinkPaused(false)
        gpui_ios_will_enter_foreground(nil)
    }

    func applicationDidBecomeActive(_ application: UIApplication) {
        setDisplayLinkPaused(false)
        gpui_ios_did_become_active(nil)
    }

    func applicationWillResignActive(_ application: UIApplication) {
        setDisplayLinkPaused(true)
        gpui_ios_will_resign_active(nil)
    }

    func applicationDidEnterBackground(_ application: UIApplication) {
        setDisplayLinkPaused(true)
        gpui_ios_did_enter_background(nil)
    }

    func applicationWillTerminate(_ application: UIApplication) {
        displayLink?.invalidate()
        displayLink = nil
        gpui_ios_will_terminate(nil)
    }
}
