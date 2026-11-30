import CryptoKit
import Foundation
import Security

struct DownloadedFile: Sendable {
  let url: URL
  let status: Int
  let etag: String?
  let modified: String?
}

// One job and one serial delegate queue per download. The lock arbitrates cancellation with start.
final class LocalDownload: NSObject, URLSessionDownloadDelegate, @unchecked Sendable {
  private let hosts: Set<String>
  private let port: Int?
  private let limit: Int64
  private let lock = NSLock()
  private var task: URLSessionDownloadTask?
  private var cancelled = false
  private var completion: CheckedContinuation<DownloadedFile, any Error>?
  private var result: Result<DownloadedFile, any Error>?

  init(hosts: Set<String>, port: Int? = nil, limit: Int64) {
    self.hosts = hosts
    self.port = port
    self.limit = limit
  }
  private func accepts(_ url: URL?) -> Bool {
    guard let url, url.scheme?.lowercased() == "https", let host = url.host?.lowercased(),
      hosts.contains(host), url.user == nil, url.password == nil
    else { return false }
    return (url.port ?? 443) == (port ?? 443)
  }
  func fetch(_ request: URLRequest) async throws -> DownloadedFile {
    guard accepts(request.url) else { throw URLError(.unsupportedURL) }
    return try await withTaskCancellationHandler {
      try await withCheckedThrowingContinuation { continuation in
        let config = URLSessionConfiguration.ephemeral
        config.urlCache = nil
        config.httpCookieStorage = nil
        config.httpShouldSetCookies = false
        config.urlCredentialStorage = nil
        config.timeoutIntervalForRequest = 60
        config.timeoutIntervalForResource = 600
        let queue = OperationQueue()
        queue.maxConcurrentOperationCount = 1
        let session = URLSession(configuration: config, delegate: self, delegateQueue: queue)
        let task = session.downloadTask(with: request)
        completion = continuation
        lock.withLock {
          self.task = task
          task.resume()
          if cancelled { task.cancel() }
        }
      }
    } onCancel: {
      self.lock.withLock {
        self.cancelled = true
        self.task?.cancel()
      }
    }
  }
  func urlSession(
    _ session: URLSession, task: URLSessionTask,
    willPerformHTTPRedirection response: HTTPURLResponse,
    newRequest request: URLRequest, completionHandler: @escaping @Sendable (URLRequest?) -> Void
  ) {
    guard accepts(request.url) else {
      completionHandler(nil)
      return
    }
    var redirected = request
    if request.url?.host?.lowercased() != response.url?.host?.lowercased() {
      redirected.setValue(nil, forHTTPHeaderField: "Authorization")
    }
    completionHandler(redirected)
  }
  func urlSession(
    _ session: URLSession, downloadTask: URLSessionDownloadTask, didWriteData bytesWritten: Int64,
    totalBytesWritten: Int64, totalBytesExpectedToWrite: Int64
  ) {
    if totalBytesWritten > limit || totalBytesExpectedToWrite > limit {
      result = .failure(URLError(.dataLengthExceedsMaximum))
      downloadTask.cancel()
    }
  }
  func urlSession(
    _ session: URLSession, downloadTask: URLSessionDownloadTask,
    didFinishDownloadingTo location: URL
  ) {
    guard result == nil else { return }
    result = Result {
      guard let response = downloadTask.response as? HTTPURLResponse, accepts(response.url) else {
        throw URLError(.badServerResponse)
      }
      let size = try location.resourceValues(forKeys: [.fileSizeKey]).fileSize
      guard let size, Int64(size) <= limit else { throw URLError(.dataLengthExceedsMaximum) }
      let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
      try FileManager.default.moveItem(at: location, to: url)
      return DownloadedFile(
        url: url, status: response.statusCode, etag: response.value(forHTTPHeaderField: "ETag"),
        modified: response.value(forHTTPHeaderField: "Last-Modified"))
    }
  }
  func urlSession(
    _ session: URLSession, task: URLSessionTask, didCompleteWithError error: (any Error)?
  ) {
    defer {
      completion = nil
      session.finishTasksAndInvalidate()
      lock.withLock { self.task = nil }
    }
    completion?.resume(with: result ?? .failure(error ?? URLError(.badServerResponse)))
  }
}

enum GeoDownloader {
  static let service = "io.github.flamingoff.netglobe.maxmind"
  static let hosts: Set<String> = [
    "download.maxmind.com",
    "mm-prod-geoip-databases.a2649acb697e2c09b632799562c076f2.r2.cloudflarestorage.com",
  ]

  static func key(_ account: String) -> String? {
    let lookup: [String: Any] = [
      kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service,
      kSecAttrAccount as String: account, kSecReturnData as String: true,
      kSecMatchLimit as String: kSecMatchLimitOne,
    ]
    var output: CFTypeRef?
    guard SecItemCopyMatching(lookup as CFDictionary, &output) == errSecSuccess,
      let bytes = output as? Data
    else { return nil }
    return String(data: bytes, encoding: .utf8)
  }
  static func save(_ password: String, for account: String) throws {
    var key: [String: Any] = [
      kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service,
      kSecAttrAccount as String: account,
    ]
    let data = Data(password.utf8)
    var status = SecItemUpdate(key as CFDictionary, [kSecValueData as String: data] as CFDictionary)
    if status == errSecItemNotFound {
      key[kSecValueData as String] = data
      key[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
      status = SecItemAdd(key as CFDictionary, nil)
    }
    guard status == errSecSuccess else {
      throw EngineFailure(message: String(localized: "Unable to save the license key in Keychain."))
    }
  }

  enum ResponseError: LocalizedError {
    case credentials, quota
    var errorDescription: String? {
      switch self {
      case .credentials: String(localized: "MaxMind rejected the credentials.")
      case .quota: String(localized: "MaxMind download limit reached. Try again in 24 hours.")
      }
    }
  }

  static func install(
    edition: String, account: String, password: String, client: EngineClient,
    previousModified: String? = nil
  ) async throws -> String? {
    guard ["GeoLite2-City", "GeoLite2-ASN"].contains(edition), !account.isEmpty, !password.isEmpty
    else {
      throw EngineFailure(
        message: String(localized: "Enter your MaxMind account ID and license key."))
    }
    let authorization = "Basic " + Data((account + ":" + password).utf8).base64EncodedString()
    func download(_ suffix: String, limit: Int64, method: String = "GET") async throws
      -> DownloadedFile
    {
      let url = URL(
        string: "https://download.maxmind.com/geoip/databases/\(edition)/download?suffix=\(suffix)")!
      var request = URLRequest(url: url)
      request.httpMethod = method
      request.setValue(authorization, forHTTPHeaderField: "Authorization")
      let file = try await LocalDownload(hosts: hosts, limit: limit).fetch(request)
      if file.status == 200 || (suffix.hasSuffix("sha256") && file.status == 404) { return file }
      try? FileManager.default.removeItem(at: file.url)
      switch file.status {
      case 401, 403: throw ResponseError.credentials
      case 429: throw ResponseError.quota
      default: throw URLError(.badServerResponse)
      }
    }
    if let previousModified {
      let info = try await download("tar.gz", limit: 256 * 1024 * 1024, method: "HEAD")
      defer { try? FileManager.default.removeItem(at: info.url) }
      if info.modified == previousModified { return previousModified }
    }
    let archive = try await download("tar.gz", limit: 256 * 1024 * 1024)
    defer { try? FileManager.default.removeItem(at: archive.url) }
    let checksum = try await download("tar.gz.sha256", limit: 4096)
    defer { try? FileManager.default.removeItem(at: checksum.url) }
    if checksum.status == 200 {
      let expected = try String(contentsOf: checksum.url, encoding: .utf8).split(
        whereSeparator: \.isWhitespace
      ).first?.lowercased()
      var hash = SHA256()
      let input = try FileHandle(forReadingFrom: archive.url)
      defer { try? input.close() }
      while let block = try input.read(upToCount: 1 << 20), !block.isEmpty {
        hash.update(data: block)
      }
      let actual = hash.finalize().map { String(format: "%02x", $0) }.joined()
      guard expected == actual else {
        throw EngineFailure(message: String(localized: "The database checksum did not match."))
      }
    }
    let args = try JSONEncoder().encode(["path": archive.url.path, "edition": edition])
    _ = try await client.commandResult("geo.install_archive", data: args)
    return archive.modified
  }
}

@MainActor @Observable final class GeoMaintenance {
  var busy = false
  var message = ""
  private let defaults = UserDefaults.standard
  private let day: Double = 86_400
  private let prefix = "geo.maxmind."

  func install(edition: String, account: String, password: String, client: EngineClient) async {
    guard !busy else { return }
    busy = true
    message = ""
    defer { busy = false }
    let account = account.trimmingCharacters(in: .whitespacesAndNewlines)
    let secret = password.isEmpty ? (GeoDownloader.key(account) ?? "") : password
    do {
      let modified = try await GeoDownloader.install(
        edition: edition, account: account, password: secret, client: client)
      try GeoDownloader.save(secret, for: account)
      defaults.set(account, forKey: "maxmind.account")
      defaults.set(true, forKey: prefix + edition + ".managed")
      schedule(edition, modified)
      message = String(localized: "Database installed.")
    } catch {
      message = error.localizedDescription
      if defaults.bool(forKey: prefix + edition + ".managed") {
        await reportFailure(edition, client)
      }
    }
  }

  func refreshIfDue(client: EngineClient) async {
    guard defaults.bool(forKey: "geo.autoUpdate"), !busy,
      let account = defaults.string(forKey: "maxmind.account")
    else { return }
    let now = Date().timeIntervalSince1970
    for edition in ["GeoLite2-City", "GeoLite2-ASN"] {
      let key = prefix + edition
      guard defaults.bool(forKey: key + ".managed"), defaults.double(forKey: key + ".next") <= now,
        defaults.bool(forKey: "geo.autoUpdate"), !busy
      else { continue }
      busy = true
      defer { busy = false }
      do {
        let slots = try await client.geoSlots()
        let slot = slots[edition == "GeoLite2-City" ? "city" : "asn"]
        guard slot?.source == "maxmind" else {
          defaults.set(false, forKey: key + ".managed")
          continue
        }
        guard let secret = GeoDownloader.key(account) else {
          throw GeoDownloader.ResponseError.credentials
        }
        let modified = try await GeoDownloader.install(
          edition: edition, account: account, password: secret,
          client: client,
          previousModified: slot?.active == true ? defaults.string(forKey: key + ".modified") : nil)
        schedule(edition, modified)
        message = String(localized: "Geographic databases are up to date.")
      } catch {
        let before = defaults.double(forKey: key + ".backoff")
        let wait = error is GeoDownloader.ResponseError ? day : min(day, max(3600, before * 2))
        defaults.set(wait, forKey: key + ".backoff")
        defaults.set(now + wait, forKey: key + ".next")
        message = error.localizedDescription
        await reportFailure(edition, client)
      }
    }
  }

  private func reportFailure(_ edition: String, _ client: EngineClient) async {
    if let args = try? JSONEncoder().encode(["edition": edition]) {
      _ = try? await client.commandResult("geo.update_failed", data: args)
    }
  }

  private func schedule(_ edition: String, _ modified: String?) {
    let key = prefix + edition
    defaults.set(modified, forKey: key + ".modified")
    defaults.set(0, forKey: key + ".backoff")
    defaults.set(Date().timeIntervalSince1970 + day, forKey: key + ".next")
  }
}
