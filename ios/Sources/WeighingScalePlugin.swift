import SwiftRs
import Tauri
import UIKit
import WebKit

/// The iOS transport: lists the devices a scale could be on and passes bytes to the Rust engine.
/// Rust calls: listPorts, open, write, read, close.
///
/// iOS doesn't let apps open USB-serial adapters (only MFi accessories), so the planned
/// transport is Bluetooth LE serial modules (and network scales). Until then it lists nothing.
class WeighingScalePlugin: Plugin {
  private let notYet = "Scales on iOS are not supported yet (Bluetooth LE is planned)"

  @objc public func listPorts(_ invoke: Invoke) throws {
    invoke.resolve(["ports": [] as [Any]])
  }

  @objc public func open(_ invoke: Invoke) throws {
    invoke.reject(notYet)
  }

  @objc public func write(_ invoke: Invoke) throws {
    invoke.reject(notYet)
  }

  @objc public func read(_ invoke: Invoke) throws {
    invoke.reject(notYet)
  }

  @objc public func close(_ invoke: Invoke) throws {
    invoke.resolve()
  }
}

@_cdecl("init_plugin_weighing_scale")
public func initPlugin() -> Plugin {
  return WeighingScalePlugin()
}
