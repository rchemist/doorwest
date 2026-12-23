// 구형·내장 WebKit에서 빠진 표준 기능 메우기. main.ts가 가장 먼저 불러온다.
// pdf.js 6의 getTextContent는 `for await (… of ReadableStream)`을 쓰는데, iOS WKWebView에는
// ReadableStream 비동기 반복이 없어 PDF 글자 읽기(보내기 전 점검·서명 자리·글상자 크기)가 모두 실패했다.
type RS = ReadableStream & { values?: unknown; [Symbol.asyncIterator]?: unknown };
const proto = (globalThis.ReadableStream?.prototype ?? null) as RS | null;
if (proto && !proto[Symbol.asyncIterator]) {
  async function* values(this: ReadableStream, opts?: { preventCancel?: boolean }) {
    const reader = this.getReader();
    try {
      for (;;) {
        const { done, value } = await reader.read();
        if (done) return;
        yield value;
      }
    } finally {
      if (!opts?.preventCancel) await reader.cancel().catch(() => {});
      reader.releaseLock();
    }
  }
  Object.defineProperty(proto, 'values', { value: values, writable: true, configurable: true });
  Object.defineProperty(proto, Symbol.asyncIterator, { value: values, writable: true, configurable: true });
}
