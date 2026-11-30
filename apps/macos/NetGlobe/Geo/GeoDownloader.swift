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

  static func install(edition: String, account: String, password: String, client: EngineClient)
    async throws
  {
    guard ["GeoLite2-City", "GeoLite2-ASN"].contains(edition), !account.isEmpty, !password.isEmpty
    else {
      throw EngineFailure(
        message: String(localized: "Enter your MaxMind account ID and license key."))
    }
    let authorization = "Basic " + Data((account + ":" + password).utf8).base64EncodedString()
    func download(_ suffix: String, limit: Int64) async throws -> DownloadedFile {
      let url = URL(
        string: "https://download.maxmind.com/geoip/databases/\(edition)/download?suffix=\(suffix)")!
      var request = URLRequest(url: url)
      request.setValue(authorization, forHTTPHeaderField: "Authorization")
      let file = try await LocalDownload(hosts: hosts, limit: limit).fetch(request)
      if file.status == 200 || (suffix.hasSuffix("sha256") && file.status == 404) { return file }
      try? FileManager.default.removeItem(at: file.url)
      switch file.status {
      case 401, 403:
        throw EngineFailure(message: String(localized: "MaxMind rejected the credentials."))
      case 429:
        throw EngineFailure(
          message: String(localized: "MaxMind download limit reached. Try again in 24 hours."))
      default: throw URLError(.badServerResponse)
      }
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
  }
}
