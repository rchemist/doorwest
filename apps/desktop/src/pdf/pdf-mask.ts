// 보내기 전 번호 가리기: 주민등록번호·계좌 같은 번호가 있는 쪽을 그림으로 굳혀 검게 칠한 사본을 만든다.
// 찾기·가리기는 폰 앱과 같은 모듈이다. 번호 원문은 화면·로그에 남기지 않는다.
import { confirmDialog, notice } from '../dialog';
import { t, tx } from '../i18n';
import { folderOf } from '../platform';
import { pickSavePath, saveDocNew, type DocRecord } from '../store';
import type { PdfEditor } from './pdf-editor';

/** 가린 사본을 저장했으면 부를 일(그 사본을 새 탭으로 연다). main.ts가 넣는다. */
export const maskHooks: { open(path: string): Promise<unknown> } = { open: async () => {} };

export async function maskNumbers(editor: PdfEditor, record: DocRecord): Promise<void> {
  const done = editor.busy(t('번호를 찾는 중'));
  let check: Awaited<ReturnType<typeof import('../../../mobile/src/pdf-redact')['checkPdf']>> | null = null;
  try {
    const { checkPdf } = await import('../../../mobile/src/pdf-redact');
    check = await checkPdf(await editor.exportBytes(), editor.documentPassword);
    done();
    if (!check.findings.length) {
      notice(t('가릴 번호를 찾지 못했습니다. 그림으로만 된 쪽은 확인하지 못합니다'));
      return;
    }
    const choice = await confirmDialog({
      title: t('번호 가리기'),
      message: tx('{n}개의 번호를 찾았습니다({p}쪽). 가린 사본은 따로 저장하며 원본은 그대로 둡니다.', {
        n: check.findings.length,
        p: check.pages.join(', '),
      }),
      buttons: [t('가린 사본 저장'), t('취소')],
    });
    if (choice !== 0) return;
    const base = record.name.replace(/\.pdf$/i, '');
    const target = await pickSavePath(`${base}-${t('가림')}.pdf`, folderOf(record.path));
    if (!target) return;
    if (target === record.path) {
      notice(t('원본과 다른 이름으로 저장해 주세요'));
      return;
    }
    const busy = editor.busy(t('가린 사본을 만드는 중'));
    try {
      await saveDocNew(target, await check.masked(), 'save');
    } finally {
      busy();
    }
    await maskHooks.open(target);
  } catch (e) {
    console.warn('DW pdf mask failed', e);
    notice(t('번호를 가리지 못했습니다'));
  } finally {
    done();
    check?.close();
  }
}
