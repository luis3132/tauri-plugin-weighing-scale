import CoreBluetooth
import Foundation

/// Bytes received and not read yet. Thread-safe.
final class Inbox {
  private let condition = NSCondition()
  private var data = Data()
  private var failure: String?

  func push(_ bytes: Data) {
    condition.lock()
    data.append(bytes)
    // Nobody reads a scale that is never asked: don't grow without limit.
    if data.count > 65536 { data = data.suffix(32768) }
    condition.broadcast()
    condition.unlock()
  }

  func fail(_ message: String) {
    condition.lock()
    failure = message
    condition.broadcast()
    condition.unlock()
  }

  /// Waits up to `timeout` for bytes and returns at most `max`; empty if none came.
  func take(max: Int, timeout: TimeInterval) throws -> Data {
    let deadline = Date().addingTimeInterval(timeout)
    condition.lock()
    defer { condition.unlock() }
    while data.isEmpty {
      if let failure = failure { throw ScaleError(failure) }
      if !condition.wait(until: deadline) { return Data() }
    }
    let out = data.prefix(max)
    data.removeFirst(out.count)
    return Data(out)
  }
}

struct ScaleError: LocalizedError {
  let message: String
  init(_ message: String) { self.message = message }
  var errorDescription: String? { message }
}

/// The serial-over-BLE services cheap modules use: where to write, where the scale's bytes come.
enum BleUart {
  struct Service {
    let service: CBUUID
    let rx: CBUUID  // written by the app
    let tx: CBUUID  // notified by the module
  }

  static let services: [Service] = [
    // Nordic UART.
    Service(
      service: CBUUID(string: "6E400001-B5A3-F393-E0A9-E50E24DCCA9E"),
      rx: CBUUID(string: "6E400002-B5A3-F393-E0A9-E50E24DCCA9E"),
      tx: CBUUID(string: "6E400003-B5A3-F393-E0A9-E50E24DCCA9E")),
    // HM-10 / CC254x: one characteristic for both.
    Service(service: CBUUID(string: "FFE0"), rx: CBUUID(string: "FFE1"), tx: CBUUID(string: "FFE1")),
    // Microchip / ISSC transparent UART.
    Service(
      service: CBUUID(string: "49535343-FE7D-4AE5-8FA9-9FAFD205E455"),
      rx: CBUUID(string: "49535343-8841-43F4-A8D4-ECBE34729BB3"),
      tx: CBUUID(string: "49535343-1E4D-4BD9-BA61-23C647249616")),
    // Common on cheap modules: FFF1 notifies, FFF2 is written.
    Service(service: CBUUID(string: "FFF0"), rx: CBUUID(string: "FFF2"), tx: CBUUID(string: "FFF1")),
  ]

  static var serviceIds: [CBUUID] { services.map { $0.service } }
}

/// One CBCentralManager for the plugin. Its callbacks run on `queue`.
final class BleCentral: NSObject, CBCentralManagerDelegate {
  static let shared = BleCentral()

  let queue = DispatchQueue(label: "com.luis3132.weighing_scale.ble")
  private var manager: CBCentralManager!
  private let stateReady = DispatchSemaphore(value: 0)
  private var found: [UUID: (CBPeripheral, String?)] = [:]
  private var links: [UUID: BleLink] = [:]

  private override init() {
    super.init()
    manager = CBCentralManager(delegate: self, queue: queue)
  }

  /// Waits until Bluetooth is on. Returns why not, if it isn't.
  func waitUntilOn(timeout: TimeInterval = 3) -> String? {
    if manager.state == .unknown || manager.state == .resetting {
      _ = stateReady.wait(timeout: .now() + timeout)
    }
    switch manager.state {
    case .poweredOn: return nil
    case .unauthorized: return "Bluetooth permission not granted"
    case .poweredOff: return "Bluetooth is turned off"
    case .unsupported: return "this device has no Bluetooth LE"
    default: return "Bluetooth is not ready"
    }
  }

  /// Serial modules connected to the system, and the ones advertising nearby for `seconds`.
  func scan(seconds: TimeInterval) -> [(UUID, String?)] {
    if waitUntilOn() != nil { return [] }
    var result: [(UUID, String?)] = []
    queue.sync {
      found = [:]
      for p in manager.retrieveConnectedPeripherals(withServices: BleUart.serviceIds) {
        found[p.identifier] = (p, p.name)
      }
      manager.scanForPeripherals(withServices: BleUart.serviceIds, options: nil)
    }
    Thread.sleep(forTimeInterval: seconds)
    queue.sync {
      manager.stopScan()
      result = found.map { ($0.key, $0.value.1) }
    }
    return result
  }

  func connect(_ id: UUID) throws -> BleLink {
    if let why = waitUntilOn() { throw ScaleError(why) }
    var link: BleLink?
    queue.sync {
      let peripheral = found[id]?.0 ?? manager.retrievePeripherals(withIdentifiers: [id]).first
      if let peripheral = peripheral {
        let l = BleLink(peripheral: peripheral, central: self)
        links[id] = l
        link = l
        manager.connect(peripheral, options: nil)
      }
    }
    guard let link = link else {
      throw ScaleError("the Bluetooth LE device \(id) is not in range; list the ports again")
    }
    do {
      try link.waitReady()
    } catch {
      disconnect(link)
      throw error
    }
    return link
  }

  func disconnect(_ link: BleLink) {
    queue.async {
      self.links.removeValue(forKey: link.peripheral.identifier)
      self.manager.cancelPeripheralConnection(link.peripheral)
    }
  }

  // MARK: CBCentralManagerDelegate

  func centralManagerDidUpdateState(_ central: CBCentralManager) {
    if central.state != .unknown && central.state != .resetting { stateReady.signal() }
  }

  func centralManager(
    _ central: CBCentralManager, didDiscover peripheral: CBPeripheral,
    advertisementData: [String: Any], rssi RSSI: NSNumber
  ) {
    let name = advertisementData[CBAdvertisementDataLocalNameKey] as? String ?? peripheral.name
    found[peripheral.identifier] = (peripheral, name)
  }

  func centralManager(_ central: CBCentralManager, didConnect peripheral: CBPeripheral) {
    links[peripheral.identifier]?.connected()
  }

  func centralManager(
    _ central: CBCentralManager, didFailToConnect peripheral: CBPeripheral, error: Error?
  ) {
    links[peripheral.identifier]?.failed(error?.localizedDescription ?? "can't connect")
  }

  func centralManager(
    _ central: CBCentralManager, didDisconnectPeripheral peripheral: CBPeripheral, error: Error?
  ) {
    links.removeValue(forKey: peripheral.identifier)?.failed("the scale disconnected")
  }
}

/// A connected Bluetooth LE serial module. Callbacks run on the central's queue.
final class BleLink: NSObject, CBPeripheralDelegate {
  let peripheral: CBPeripheral
  private weak var central: BleCentral?
  private let inbox = Inbox()
  private let ready = DispatchSemaphore(value: 0)
  private var setupError: String?
  private var isReady = false
  private var writeChar: CBCharacteristic?
  private var writeType: CBCharacteristicWriteType = .withResponse
  private let written = DispatchSemaphore(value: 0)

  init(peripheral: CBPeripheral, central: BleCentral) {
    self.peripheral = peripheral
    self.central = central
    super.init()
    peripheral.delegate = self
  }

  func waitReady() throws {
    if ready.wait(timeout: .now() + 15) == .timedOut {
      throw ScaleError("the Bluetooth LE device didn't answer")
    }
    if let e = setupError { throw ScaleError(e) }
  }

  func connected() {
    peripheral.discoverServices(BleUart.serviceIds)
  }

  func failed(_ message: String) {
    if isReady {
      inbox.fail(message)
    } else if setupError == nil {
      setupError = message
      ready.signal()
    }
  }

  func write(_ data: Data) throws {
    guard let c = writeChar else { throw ScaleError("not connected") }
    let size = max(20, peripheral.maximumWriteValueLength(for: writeType))
    var offset = 0
    while offset < data.count {
      let chunk = data.subdata(in: offset..<min(data.count, offset + size))
      central?.queue.async { self.peripheral.writeValue(chunk, for: c, type: self.writeType) }
      if writeType == .withResponse {
        _ = written.wait(timeout: .now() + 2)
      } else {
        Thread.sleep(forTimeInterval: 0.02)
      }
      offset += chunk.count
    }
  }

  func read(max: Int, timeout: TimeInterval) throws -> Data {
    try inbox.take(max: max, timeout: timeout)
  }

  func close() {
    central?.disconnect(self)
  }

  // MARK: CBPeripheralDelegate

  func peripheral(_ peripheral: CBPeripheral, didDiscoverServices error: Error?) {
    if let error = error { return failed(error.localizedDescription) }
    let services = peripheral.services ?? []
    if services.isEmpty {
      return failed("this Bluetooth LE device has no serial service a scale would use")
    }
    for s in services { peripheral.discoverCharacteristics(nil, for: s) }
  }

  func peripheral(
    _ peripheral: CBPeripheral, didDiscoverCharacteristicsFor service: CBService, error: Error?
  ) {
    if writeChar != nil { return }
    if let error = error { return failed(error.localizedDescription) }
    guard let known = BleUart.services.first(where: { $0.service == service.uuid }) else { return }
    let chars = service.characteristics ?? []
    let canNotify: (CBCharacteristic) -> Bool = {
      $0.properties.contains(.notify) || $0.properties.contains(.indicate)
    }
    let canWrite: (CBCharacteristic) -> Bool = {
      $0.properties.contains(.write) || $0.properties.contains(.writeWithoutResponse)
    }
    guard
      let notify = chars.first(where: { $0.uuid == known.tx && canNotify($0) })
        ?? chars.first(where: canNotify),
      let write = chars.first(where: { $0.uuid == known.rx && canWrite($0) })
        ?? chars.first(where: canWrite)
    else { return }
    writeChar = write
    writeType = write.properties.contains(.writeWithoutResponse) ? .withoutResponse : .withResponse
    peripheral.setNotifyValue(true, for: notify)
  }

  func peripheral(
    _ peripheral: CBPeripheral, didUpdateNotificationStateFor characteristic: CBCharacteristic,
    error: Error?
  ) {
    if let error = error { return failed(error.localizedDescription) }
    if !isReady {
      isReady = true
      ready.signal()
    }
  }

  func peripheral(
    _ peripheral: CBPeripheral, didUpdateValueFor characteristic: CBCharacteristic, error: Error?
  ) {
    if let value = characteristic.value, error == nil { inbox.push(value) }
  }

  func peripheral(
    _ peripheral: CBPeripheral, didWriteValueFor characteristic: CBCharacteristic, error: Error?
  ) {
    written.signal()
  }
}
