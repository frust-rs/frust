import UIKit
import UIKit.UIGestureRecognizerSubclass
import QuartzCore
import CFrustFFI

/// The view a frust hosted surface draws on: one per hosted id, built by
/// `FrustViewHost` on the `hostedSurface` op and let go on
/// `disposeHostedSurface`. A caller (a native sheet) takes it with
/// `+[FrustViewHost acquireHostedSurface:]`, places it in its own view
/// controller, possibly in another window, and hands it back with
/// `+[FrustViewHost releaseHostedSurface:]`. The iOS mirror of Android's
/// `dev.frust.FrustHostedSurfaceView`.
///
/// **Surface.** A non-opaque `CAMetalLayer` sublayer (never the backing layer:
/// the render thread configures it), kept at the view's bounds and scale on the
/// main thread. Its `presentsWithTransaction` mirrors the main layer's
/// (`FrustViewController.synchronizesPresentWithPlatformViews`), exactly as an
/// overlay layer's does: armed, the render thread parks the hosted frame with
/// the main one and the display-link tick presents them together inside its
/// `CATransaction`, so the hosted content moves with the native geometry of
/// that tick (a sheet's detent drag); unarmed, the render thread presents it
/// and the flag stays off, since a layer presenting with a transaction off a
/// thread that commits none never reaches the screen.
///
/// **Size.** The subtree is laid out to THIS view's bounds, reported from
/// `layoutSubviews` and on every window change, less the keyboard's overlap
/// with the view (so a field inside stays above the keyboard). Leaving the
/// window withdraws the surface at the end of the current main-queue turn
/// unless the view is back in a window by then (a move between controllers
/// keeps its surface).
///
/// **Touch.** The view takes the touches that land on it and forwards one
/// contact per gesture, the first, in view-local points; frust answers each
/// with the scroll it consumed. A gesture always ends: its own end, a cancel
/// when UIKit takes the touches away (the sheet's pan recognizing), or a cancel
/// when the view is released, disposed or leaves its window.
///
/// **Drag hand-off.** The view's `FrustHostedDragRecognizer` decides who owns a
/// drag on the first move past frust's own slop: if frust consumed scroll for
/// it, the recognizer begins, and every other pan recognizer (the sheet's)
/// waits for it to fail, so it fails; if frust consumed nothing, the recognizer
/// fails, the sheet's pan takes the drag and UIKit cancels this view's touches.
/// So default clamping physics hand an edge drag to the sheet and bouncing
/// keeps the sheet still. Its `cancelsTouchesInView` stays false.
///
/// **Keyboard.** Never the first responder: `FrustView` stays the one text
/// input responder, and a frust field inside this surface drives it through
/// the IME state, which names this surface (`"hostedSurface"`).
///
/// **Accessibility.** `FrustViewHost` attaches an AccessKit adapter of its own
/// to this view as it builds it (`frust_hosted_init_accessibility`): it vends
/// exactly this surface's nodes, with frames in this view's coordinates, and
/// the main view no longer vends them. Every method runs on the main thread.
@objc(FrustHostedSurfaceView)
final class FrustHostedSurfaceView: UIView, UIGestureRecognizerDelegate {
    /// The hosted id this view draws, as the `hostedSurface` op carried it.
    @objc let surfaceId: UInt64

    /// The layer Frust renders into: a sublayer of this view's plain backing
    /// layer, whose delegate is the shared non-view action helper (as in
    /// `FrustView`). It lives as long as this view, which is what lets the host
    /// key a disposed view by this layer's pointer until Rust hands it back
    /// (only while Rust still holds it at the dispose).
    let metalLayer = CAMetalLayer()

    /// Retained here because `CALayer.delegate` is weak.
    private let metalLayerActions = FrustMetalLayerActions()

    /// The host that built this view: its handle, its touch hook. Weak, so a
    /// view a sheet still holds after its controller went calls nothing.
    private weak var host: FrustViewHost?

    /// The drag recognizer that hands a drag frust cannot take to the sheet.
    private let dragRecognizer = FrustHostedDragRecognizer()

    /// What the last report handed Rust, so an unchanged layout reports
    /// nothing; `nil` while nothing is attached.
    private var lastReport: Report?

    /// A pending end-of-turn withdraw after leaving the window.
    private var withdrawScheduled = false

    /// Set once `FrustViewHost` disposed the view: it reports nothing again.
    private var disposed = false

    /// The keyboard's end frame in screen coordinates, `nil` while it is hidden.
    private var keyboardScreenFrame: CGRect?

    /// The forwarded contact, between its began and its end or cancel.
    private var activeTouch: ObjectIdentifier?
    /// Whether frust holds an open gesture (a began without its end or cancel).
    private var gestureOpen = false
    /// The position frust last saw, for a cancel UIKit did not send.
    private var lastPoint: CGPoint = .zero
    /// The last forwarded move's timestamp and answer: the recognizer and the
    /// view both see each move, and frust must get it once.
    private var lastMoveTimestamp: TimeInterval = -1
    private var lastMoveConsumed: CGPoint = .zero

    private struct Report: Equatable {
        var width: UInt32
        var height: UInt32
        var scale: CGFloat
        var keyboardOverlap: CGFloat
    }

    init(surfaceId: UInt64, host: FrustViewHost, presentsWithTransaction: Bool) {
        self.surfaceId = surfaceId
        self.host = host
        super.init(frame: .zero)
        isOpaque = false
        backgroundColor = .clear
        metalLayer.delegate = metalLayerActions
        metalLayer.isOpaque = false
        metalLayer.presentsWithTransaction = presentsWithTransaction
        metalLayer.frame = bounds
        layer.addSublayer(metalLayer)

        dragRecognizer.cancelsTouchesInView = false
        dragRecognizer.delaysTouchesBegan = false
        dragRecognizer.delaysTouchesEnded = false
        dragRecognizer.delegate = self
        dragRecognizer.forwardMove = { [weak self] touch in
            self?.forwardMove(touch) ?? .zero
        }
        addGestureRecognizer(dragRecognizer)

        NotificationCenter.default.addObserver(
            self, selector: #selector(keyboardWillChangeFrame(_:)),
            name: UIResponder.keyboardWillChangeFrameNotification, object: nil)
        NotificationCenter.default.addObserver(
            self, selector: #selector(keyboardWillHide(_:)),
            name: UIResponder.keyboardWillHideNotification, object: nil)
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    deinit {
        NotificationCenter.default.removeObserver(self)
    }

    /// Never the first responder: `FrustView` stays the one text-input
    /// responder, whichever surface the focused field is in.
    override var canBecomeFirstResponder: Bool { false }

    // MARK: - Size and surface

    /// Keeps the sublayer at the view's bounds and scale on the main thread,
    /// then reports the size the subtree is laid out to.
    override func layoutSubviews() {
        super.layoutSubviews()
        let scale = displayScale()
        if contentScaleFactor != scale { contentScaleFactor = scale }
        metalLayer.frame = bounds
        metalLayer.contentsScale = scale
        report()
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window != nil {
            withdrawScheduled = false
            setNeedsLayout()
            report()
        } else {
            scheduleWithdraw()
        }
    }

    /// The display scale to lay out and render at: the trait collection's (it
    /// follows the scene's screen), else the window scene's screen.
    private func displayScale() -> CGFloat {
        let traitScale = traitCollection.displayScale
        if traitScale > 0 { return traitScale }
        if let screenScale = window?.windowScene?.screen.scale, screenScale > 0 {
            return screenScale
        }
        return contentScaleFactor > 0 ? contentScaleFactor : 1
    }

    /// Hand Rust this view's layer, pixel size, scale and keyboard overlap when
    /// any of them changed (or always with `force`). Only while in a window.
    private func report(force: Bool = false) {
        guard !disposed, window != nil, let host else { return }
        let scale = displayScale()
        let next = Report(
            width: UInt32(max(0, (bounds.width * scale).rounded())),
            height: UInt32(max(0, (bounds.height * scale).rounded())),
            scale: scale,
            keyboardOverlap: keyboardOverlap())
        guard force || next != lastReport else { return }
        lastReport = next
        host.hostedSurfaceChanged(
            surfaceId, layer: metalLayer, width: next.width, height: next.height,
            scale: next.scale, keyboardOverlap: next.keyboardOverlap)
    }

    /// Report again whatever the last report said: a marker replaced under
    /// this id lost the report the old one held (the `hostedSurface` op came
    /// back with no size and not drawable).
    func reportAgain() {
        report(force: true)
    }

    /// Withdraw the surface at the end of this main-queue turn if the view is
    /// still out of a window then.
    private func scheduleWithdraw() {
        guard !withdrawScheduled, !disposed else { return }
        withdrawScheduled = true
        DispatchQueue.main.async { [weak self] in
            guard let self, self.withdrawScheduled else { return }
            self.withdrawScheduled = false
            guard self.window == nil, !self.disposed else { return }
            self.withdraw()
        }
    }

    /// End the open gesture, then withdraw the report and the surface.
    private func withdraw() {
        cancelGesture()
        guard lastReport != nil else { return }
        lastReport = nil
        host?.hostedSurfaceDestroyed(surfaceId)
    }

    /// `FrustViewHost` drops this view: its gesture ends, it leaves its
    /// container, and its surface is withdrawn. It reports nothing again.
    /// Answers whether Rust still holds its layer: `true` keeps the view until
    /// the layer is handed back, `false` lets it go now (nothing will come
    /// back for it, and nothing draws on it).
    @discardableResult
    func dispose() -> Bool {
        withdrawScheduled = false
        cancelGesture()
        removeFromSuperview()
        disposed = true
        lastReport = nil
        return host?.hostedSurfaceDestroyed(surfaceId) ?? false
    }

    // MARK: - Keyboard

    @objc private func keyboardWillChangeFrame(_ notification: Notification) {
        guard
            let value = notification.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? NSValue
        else { return }
        keyboardScreenFrame = value.cgRectValue
        report()
    }

    @objc private func keyboardWillHide(_ notification: Notification) {
        keyboardScreenFrame = nil
        report()
    }

    /// How much of this view the keyboard covers, in points: the intersection
    /// of its frame (delivered in the scene screen's coordinate space) with
    /// this view's bounds, converted into this view's space first.
    private func keyboardOverlap() -> CGFloat {
        guard let frame = keyboardScreenFrame, let window else { return 0 }
        let local: CGRect
        if let screen = window.windowScene?.screen {
            local = convert(frame, from: screen.coordinateSpace)
        } else {
            local = convert(frame, from: nil)
        }
        let overlap = local.intersection(bounds)
        return overlap.isNull ? 0 : overlap.height
    }

    // MARK: - Touch

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let touch = touches.first else { return }
        // A began always opens a gesture; one left open is ended first.
        if gestureOpen { cancelGesture() }
        activeTouch = ObjectIdentifier(touch)
        gestureOpen = true
        lastMoveTimestamp = -1
        _ = forward(phase: 0, at: touch.location(in: self))
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let touch = tracked(in: touches) else { return }
        _ = forwardMove(touch)
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let touch = tracked(in: touches) else { return }
        if gestureOpen {
            gestureOpen = false
            _ = forward(phase: 2, at: touch.location(in: self))
        }
        activeTouch = nil
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard tracked(in: touches) != nil else { return }
        cancelGesture()
    }

    /// The forwarded contact among `touches`, if it is there.
    private func tracked(in touches: Set<UITouch>) -> UITouch? {
        guard let activeTouch else { return nil }
        return touches.first { ObjectIdentifier($0) == activeTouch }
    }

    /// Forward one move of the forwarded contact, once: the drag recognizer
    /// sees it first and needs frust's answer, the view sees it after.
    private func forwardMove(_ touch: UITouch) -> CGPoint {
        guard gestureOpen, ObjectIdentifier(touch) == activeTouch else { return .zero }
        if touch.timestamp == lastMoveTimestamp { return lastMoveConsumed }
        lastMoveTimestamp = touch.timestamp
        lastMoveConsumed = forward(phase: 1, at: touch.location(in: self))
        return lastMoveConsumed
    }

    /// End frust's open gesture with a cancel at the position it last saw; a
    /// no-op between gestures.
    func cancelGesture() {
        activeTouch = nil
        guard gestureOpen else { return }
        gestureOpen = false
        _ = forward(phase: 3, at: lastPoint)
    }

    /// The gesture is let go from a caller that may run inside a frust export
    /// (a sheet released from an event handler): its cancel is delivered at
    /// the end of this main-queue turn instead of now, and UIKit's own cancel,
    /// if one follows, finds no open gesture.
    func abandonGesture() {
        activeTouch = nil
        guard gestureOpen else { return }
        gestureOpen = false
        let point = lastPoint
        DispatchQueue.main.async { [weak self] in
            _ = self?.forward(phase: 3, at: point)
        }
    }

    /// Send frust one contact (`frust_dispatch_hosted_touch`'s phase ABI: 0
    /// began, 1 moved, 2 ended, 3 cancelled); answers the scroll it consumed.
    private func forward(phase: UInt32, at point: CGPoint) -> CGPoint {
        lastPoint = point
        return host?.dispatchHostedTouch(surfaceId, phase: phase, at: point) ?? .zero
    }

    // MARK: - UIGestureRecognizerDelegate

    /// Every pan recognizer outside this view (the sheet's) waits for the drag
    /// recognizer to fail, without reaching into it: a drag frust takes never
    /// moves the sheet.
    func gestureRecognizer(
        _ gestureRecognizer: UIGestureRecognizer,
        shouldBeRequiredToFailBy otherGestureRecognizer: UIGestureRecognizer
    ) -> Bool {
        gestureRecognizer === dragRecognizer
            && otherGestureRecognizer is UIPanGestureRecognizer
            && otherGestureRecognizer.view !== self
    }
}

/// The hosted view's drag decision. It forwards the moves it sees to frust
/// first (the view's own `touchesMoved` follows and reuses the answer), and on
/// the first move that starts past frust's slop it begins if frust consumed
/// scroll for it and fails if frust consumed nothing. A touch that ends first
/// fails it. Never cancels or delays the view's touches.
final class FrustHostedDragRecognizer: UIGestureRecognizer {
    /// frust-core's `TOUCH_SLOP` (logical px, which are points here): a frust
    /// scroll takes a drag past it, so the decision waits for a move beyond it.
    static let frustTouchSlop: CGFloat = 18

    /// Forwards one move of the tracked touch and answers the scroll frust
    /// consumed for it. Set by the hosted view.
    var forwardMove: ((UITouch) -> CGPoint)?

    private var tracked: ObjectIdentifier?
    private var start: CGPoint = .zero
    private var previous: CGPoint = .zero

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
        super.touchesBegan(touches, with: event)
        guard tracked == nil, let touch = touches.first else { return }
        tracked = ObjectIdentifier(touch)
        start = touch.location(in: view)
        previous = start
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent) {
        super.touchesMoved(touches, with: event)
        guard let touch = touches.first(where: { ObjectIdentifier($0) == tracked }) else { return }
        switch state {
        case .possible:
            let consumed = forwardMove?(touch) ?? .zero
            let point = touch.location(in: view)
            // Decide on a move that starts past frust's slop, so frust has had
            // the chance to take the drag; earlier moves only reach frust.
            let dx = previous.x - start.x
            let dy = previous.y - start.y
            previous = point
            let slop = Self.frustTouchSlop + 1
            guard dx * dx + dy * dy > slop * slop else { return }
            state = (consumed.x != 0 || consumed.y != 0) ? .began : .failed
        case .began, .changed:
            state = .changed
        default:
            break
        }
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent) {
        super.touchesEnded(touches, with: event)
        guard touches.contains(where: { ObjectIdentifier($0) == tracked }) else { return }
        state = (state == .began || state == .changed) ? .ended : .failed
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent) {
        super.touchesCancelled(touches, with: event)
        guard touches.contains(where: { ObjectIdentifier($0) == tracked }) else { return }
        state = (state == .began || state == .changed) ? .cancelled : .failed
    }

    override func reset() {
        super.reset()
        tracked = nil
    }
}
