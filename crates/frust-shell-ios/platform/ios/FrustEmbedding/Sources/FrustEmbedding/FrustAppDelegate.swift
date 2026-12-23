import CFrustFFI
import UIKit

// The application-delegate half of Frust's iOS embedding — everything a
// generated app's `AppDelegate` used to spell out itself, so an app is left
// with:
//
//     import UIKit
//     import FrustEmbedding
//
//     @main class AppDelegate: FrustAppDelegate {}
//
// A minimal UIKit bootstrap: the app is scene-based, so the delegate just
// declares the default scene configuration and hands the rest to
// `FrustSceneDelegate`. Every method is `open` — an app that needs launch-time
// work of its own overrides one and calls `super`.
//
// The remote-notification callbacks reach only the application delegate, so
// they are forwarded to Rust, where any plugin can subscribe to them
// (`frust_plugin::apple`). Nothing here interprets them. A plugin's launch hook
// runs from `didFinishLaunchingWithOptions`, so an override that skips `super`
// also skips every hook.

/// One fetch completion handler on its way through Rust to a subscriber.
/// `@unchecked Sendable`: the handler is only ever called on the main queue.
private final class FetchCompletion: @unchecked Sendable {
    private let handler: (UIBackgroundFetchResult) -> Void

    init(_ handler: @escaping (UIBackgroundFetchResult) -> Void) {
        self.handler = handler
    }

    /// Rust may answer from any thread; UIKit is answered on the main one.
    func answer(_ code: UInt8) {
        DispatchQueue.main.async {
            self.handler(UIBackgroundFetchResult(rawValue: UInt(code)) ?? .noData)
        }
    }
}

/// Called by Rust once for an offer a subscriber took; releases the retain the
/// delegate made for it.
private let finishFetch: frust_fetch_completion_fn = { context, code in
    guard let context else { return }
    Unmanaged<FetchCompletion>.fromOpaque(context).takeRetainedValue().answer(code)
}

open class FrustAppDelegate: UIResponder, UIApplicationDelegate {
    /// Runs the launch hooks the app's Rust plugins registered. They must have
    /// run when this returns: UIKit delivers the notification that launched the
    /// app only to a delegate set by then.
    open func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        frust_did_finish_launching(launchOptions?[.remoteNotification] != nil ? 1 : 0)
        return true
    }

    open func application(
        _ application: UIApplication,
        configurationForConnecting connectingSceneSession: UISceneSession,
        options: UIScene.ConnectionOptions
    ) -> UISceneConfiguration {
        return UISceneConfiguration(
            name: "Default Configuration",
            sessionRole: connectingSceneSession.role
        )
    }

    /// Forwards the APNs device token to the Rust subscribers.
    open func application(
        _ application: UIApplication,
        didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data
    ) {
        deviceToken.withUnsafeBytes { bytes in
            frust_on_remote_notification_token(
                bytes.bindMemory(to: UInt8.self).baseAddress,
                UInt32(bytes.count)
            )
        }
    }

    /// Forwards a failed remote-notification registration to the Rust subscribers.
    open func application(
        _ application: UIApplication,
        didFailToRegisterForRemoteNotificationsWithError error: Error
    ) {
        frust_on_remote_notification_registration_failed(error.localizedDescription)
    }

    /// Hides the background remote-notification method below from UIKit unless
    /// the app declares that background mode: UIKit warns at launch when the
    /// method is implemented without it. To get the callback, including in a
    /// subclass override, add `remote-notification` to `UIBackgroundModes` in
    /// Info.plist.
    open override func responds(to aSelector: Selector!) -> Bool {
        let backgroundNotification = #selector(
            UIApplicationDelegate.application(_:didReceiveRemoteNotification:fetchCompletionHandler:)
        )
        if aSelector == backgroundNotification {
            return Self.declaresRemoteNotificationMode
        }
        return super.responds(to: aSelector)
    }

    /// Whether Info.plist `UIBackgroundModes` lists `remote-notification`.
    private static let declaresRemoteNotificationMode: Bool = {
        let modes = Bundle.main.object(forInfoDictionaryKey: "UIBackgroundModes") as? [String]
        return modes?.contains("remote-notification") ?? false
    }()

    /// Forwards a remote notification to the Rust subscribers as JSON. A
    /// subscriber may take over `completionHandler`
    /// (`AppDelegateEvent::take_completion`); it is then answered with that
    /// subscriber's result, or `.noData` after 25 seconds. When none does, it
    /// is answered with `.noData` here, whether or not anything subscribed
    /// (Flutter's engine never calls it when no plugin takes it).
    open func application(
        _ application: UIApplication,
        didReceiveRemoteNotification userInfo: [AnyHashable: Any],
        fetchCompletionHandler completionHandler: @escaping (UIBackgroundFetchResult) -> Void
    ) {
        let context = Unmanaged.passRetained(FetchCompletion(completionHandler)).toOpaque()
        frust_offer_fetch_completion(finishFetch, context)
        if let json = Self.jsonString(userInfo) {
            frust_on_remote_notification(json)
        }
        if frust_withdraw_fetch_completion() == 0 {
            // Nobody took it, so Rust never calls back for this context.
            Unmanaged<FetchCompletion>.fromOpaque(context).release()
            completionHandler(.noData)
        }
    }

    /// `userInfo` as a JSON object, without the values JSON cannot represent.
    private static func jsonString(_ userInfo: [AnyHashable: Any]) -> String? {
        guard let object = jsonValue(userInfo),
            let data = try? JSONSerialization.data(withJSONObject: object)
        else { return nil }
        return String(data: data, encoding: .utf8)
    }

    /// `value` with every non-JSON part dropped, or nil when nothing is left of
    /// it. `JSONSerialization` raises an Objective-C exception, which Swift cannot
    /// catch, on a value it does not accept, so each leaf is checked first.
    private static func jsonValue(_ value: Any) -> Any? {
        if let dictionary = value as? [AnyHashable: Any] {
            var object: [String: Any] = [:]
            for (key, element) in dictionary {
                if let key = key as? String, let element = jsonValue(element) {
                    object[key] = element
                }
            }
            return object
        }
        if let array = value as? [Any] {
            return array.compactMap(jsonValue)
        }
        return JSONSerialization.isValidJSONObject([value]) ? value : nil
    }
}
