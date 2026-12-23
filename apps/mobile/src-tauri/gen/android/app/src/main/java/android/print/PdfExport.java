package android.print;

import android.os.CancellationSignal;
import android.os.ParcelFileDescriptor;
import java.io.File;

// 인쇄 화면 없이 PrintDocumentAdapter(웹뷰 인쇄 어댑터)의 결과를 PDF 파일로 쓴다(PDF로 보내기, F3).
// LayoutResultCallback·WriteResultCallback의 생성자는 SDK에 숨겨져 있어(@hide) 같은 패키지
// 이름(android.print)에 두어야 상속할 수 있다. 런타임에서는 공개 생성자라 그대로 불린다.
public final class PdfExport {
  public interface Done {
    void onDone(boolean ok, String error);
  }

  private PdfExport() {}

  /** UI 스레드에서 부른다. 결과는 UI 스레드에서 done으로 알린다. */
  public static void write(final PrintDocumentAdapter adapter, PrintAttributes attrs, final File out,
                           final CancellationSignal cancel, final Done done) {
    adapter.onStart();
    adapter.onLayout(null, attrs, cancel, new PrintDocumentAdapter.LayoutResultCallback() {
      @Override
      public void onLayoutFinished(PrintDocumentInfo info, boolean changed) {
        final ParcelFileDescriptor fd;
        try {
          fd = ParcelFileDescriptor.open(out, ParcelFileDescriptor.MODE_CREATE | ParcelFileDescriptor.MODE_TRUNCATE
              | ParcelFileDescriptor.MODE_READ_WRITE);
        } catch (Exception e) {
          finish(adapter, null, done, false, "open: " + e);
          return;
        }
        adapter.onWrite(new PageRange[] {PageRange.ALL_PAGES}, fd, cancel, new PrintDocumentAdapter.WriteResultCallback() {
          @Override
          public void onWriteFinished(PageRange[] pages) { finish(adapter, fd, done, true, null); }

          @Override
          public void onWriteFailed(CharSequence error) { finish(adapter, fd, done, false, "write: " + error); }

          @Override
          public void onWriteCancelled() { finish(adapter, fd, done, false, "cancelled"); }
        });
      }

      @Override
      public void onLayoutFailed(CharSequence error) { finish(adapter, null, done, false, "layout: " + error); }

      @Override
      public void onLayoutCancelled() { finish(adapter, null, done, false, "cancelled"); }
    }, null);
  }

  private static void finish(PrintDocumentAdapter adapter, ParcelFileDescriptor fd, Done done, boolean ok, String error) {
    if (fd != null) {
      try { fd.close(); } catch (Exception ignored) { }
    }
    try { adapter.onFinish(); } catch (Exception ignored) { }
    done.onDone(ok, error);
  }
}
