import QuickLook
import UIKit

/// Shows files, and puts them where the person wants them.
@MainActor
final class Files: NSObject, QLPreviewControllerDataSource, UIDocumentPickerDelegate {
  private var shown: URL?
  private var choice: CheckedContinuation<Bool, Never>?

  /// The system's own look at a file, from where it can be sent on too.
  func preview(_ file: URL) -> UIViewController {
    shown = file
    let look = QLPreviewController()
    look.dataSource = self
    return look
  }

  func numberOfPreviewItems(in controller: QLPreviewController) -> Int { 1 }

  func previewController(_ controller: QLPreviewController, previewItemAt index: Int)
    -> any QLPreviewItem
  {
    (shown ?? URL(filePath: "/")) as NSURL
  }

  /// Asks where to, and puts copies there.
  func keep(_ files: [URL], show: (UIViewController) -> Bool) async -> Bool {
    choice?.resume(returning: false)
    choice = nil
    return await withCheckedContinuation { done in
      let picker = UIDocumentPickerViewController(forExporting: files, asCopy: true)
      picker.delegate = self
      choice = done
      if !show(picker) { chosen(false) }
    }
  }

  private func chosen(_ kept: Bool) {
    choice?.resume(returning: kept)
    choice = nil
  }

  func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt: [URL]) {
    chosen(true)
  }

  func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) {
    chosen(false)
  }
}
