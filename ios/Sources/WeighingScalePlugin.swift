import SwiftRs
import Tauri
import UIKit
import WebKit

class OpenArgs: Decodable {
  let port: String
}

class HandleArgs: Decodable {
  let handle: String
}

class WriteArgs: Decodable {
  let handle: String
  let data: [UInt8]
}

struct PortsResult: Encodable {
  struct Port: Encodable {
    let name: String
    let kind: String
    let product: String?
  }
  let ports: [Port]
}

struct HandleResult: Encodable {
  let handle: String
}

struct ReadResult: Encodable {
  let data: [UInt8]
}

class ReadArgs: Decodable {
  let handle: String
  let max: Int
  let timeoutMs: Int
}

/// The iOS transport. The Rust engine does the protocol: this only lists the devices a scale could
/// be on and moves bytes. Rust calls listPorts, open, write, read and close.
///
/// iOS doesn't let apps open USB-serial adapters or Bluetooth classic devices (only MFi
/// accessories), so scales come through Bluetooth LE serial modules: `ble:<peripheral UUID>`.
/// The app's Info.plist must have `NSBluetoothAlwaysUsageDescription`.
class WeighingScalePlugin: Plugin {
  private var links: [String: BleLink] = [:]
  private let lock = NSLock()
  // Listing, opening and reading wait: never on the caller's thread.
  private let work = DispatchQueue(label: "com.luis3132.weighing_scale.work", attributes: .concurrent)

  private func openLink(_ handle: String) -> BleLink? {
    lock.lock()
    defer { lock.unlock() }
    return links[handle]
  }

  @objc public func listPorts(_ invoke: Invoke) throws {
    work.async {
      let ports = BleCentral.shared.scan(seconds: 2.5).map { id, name in
        PortsResult.Port(name: "ble:\(id.uuidString)", kind: "bluetooth", product: name)
      }
      invoke.resolve(PortsResult(ports: ports))
    }
  }

  @objc public func open(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(OpenArgs.self)
    guard args.port.hasPrefix("ble:"), let id = UUID(uuidString: String(args.port.dropFirst(4)))
    else {
      invoke.reject("unknown port \(args.port): on iOS scales are Bluetooth LE (ble:<id>)")
      return
    }
    work.async {
      do {
        let link = try BleCentral.shared.connect(id)
        let handle = UUID().uuidString
        self.lock.lock()
        self.links[handle] = link
        self.lock.unlock()
        invoke.resolve(HandleResult(handle: handle))
      } catch {
        invoke.reject(error.localizedDescription)
      }
    }
  }

  @objc public func write(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(WriteArgs.self)
    guard let link = openLink(args.handle) else { return invoke.reject("not open") }
    work.async {
      do {
        try link.write(Data(args.data))
        invoke.resolve()
      } catch {
        invoke.reject(error.localizedDescription)
      }
    }
  }

  @objc public func read(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(ReadArgs.self)
    guard let link = openLink(args.handle) else { return invoke.reject("not open") }
    work.async {
      do {
        let data = try link.read(max: args.max, timeout: Double(args.timeoutMs) / 1000)
        invoke.resolve(ReadResult(data: [UInt8](data)))
      } catch {
        invoke.reject(error.localizedDescription)
      }
    }
  }

  @objc public func close(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(HandleArgs.self)
    lock.lock()
    let link = links.removeValue(forKey: args.handle)
    lock.unlock()
    link?.close()
    invoke.resolve()
  }
}

@_cdecl("init_plugin_weighing_scale")
public func initPlugin() -> Plugin {
  return WeighingScalePlugin()
}
