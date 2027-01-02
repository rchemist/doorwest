// 앱 명령 표: 도구 상자·서식 막대·네이티브 메뉴·단축키가 같은 아이디를 쓴다.
// 형식별 명령 영역(지금은 HWP)이 이 표에서 단추를 만들고, 메뉴(Rust)는 같은 id로
// 웹뷰에 이벤트를 보낸다. studio 명령이 없는 항목은 만들지 않고 숨긴다
// (죽은 단추를 두지 않는다).
//
// studioId: rhwp-studio command 아이디(~/dev/rhwp-src/rhwp-studio/src/command/commands).
// allowDialog: 대화상자를 여는 명령은 사용자가 앞에 있을 때만 true로 실행한다.

export interface AppCommand {
  /** 앱 명령 id — 메뉴 이벤트 id·단축키와 공유한다. */
  id: string;
  /** t()에 넣는 한국어 원문 키. */
  label: string;
  /** icons.svg 이름. */
  icon: string;
  /** studio 명령 id. 없으면 이 빌드에서 숨긴다(맞춤법·개인정보·메모가 여기에 해당). */
  studioId?: string;
  /** 대화상자를 여는 명령의 실행 허용 여부. */
  allowDialog?: boolean;
  /** 실행 때 함께 보내는 값. */
  params?: Record<string, unknown>;
}

/** 큰 도구 상자(HWP, 목업 순서). studioId가 없는 항목은 숨긴다. */
export const HWP_TOOLBOX: AppCommand[] = [
  { id: 'app:save', label: '저장', icon: 'tb-save' },
  // 인쇄·PDF는 studio embed에 명령이 없어(수명주기는 호스트 몫) 앱이 한다(print.ts).
  { id: 'app:print', label: '인쇄', icon: 'tb-print' },
  { id: 'app:export-pdf', label: 'PDF', icon: 'tb-pdf' },
  { id: 'cut', label: '오려 두기', icon: 'tb-cut', studioId: 'edit:cut' },
  { id: 'copy', label: '복사', icon: 'tb-copy', studioId: 'edit:copy' },
  { id: 'paste', label: '붙이기', icon: 'tb-paste', studioId: 'edit:paste' },
  { id: 'format-copy', label: '모양 복사', icon: 'tb-format-copy', studioId: 'edit:format-copy' },
  { id: 'char-shape', label: '글자 모양', icon: 'tb-char-shape', studioId: 'format:char-shape', allowDialog: true },
  { id: 'para-shape', label: '문단 모양', icon: 'tb-para-shape', studioId: 'format:para-shape', allowDialog: true },
  { id: 'insert-table', label: '표', icon: 'tb-table', studioId: 'table:create', allowDialog: true },
  { id: 'insert-image', label: '그림', icon: 'tb-image', studioId: 'insert:image', allowDialog: true },
  { id: 'insert-textbox', label: '글상자', icon: 'tb-textbox', studioId: 'insert:textbox' },
  { id: 'insert-shape', label: '도형', icon: 'tb-shape', studioId: 'insert:shape', allowDialog: true },
  { id: 'insert-footnote', label: '각주', icon: 'tb-footnote', studioId: 'insert:footnote' },
  { id: 'insert-hyperlink', label: '하이퍼링크', icon: 'tb-link', studioId: 'insert:hyperlink', allowDialog: true },
  { id: 'insert-page-number', label: '쪽 번호', icon: 'tb-page-num', studioId: 'page:page-number', allowDialog: true },
  { id: 'insert-header', label: '머리말', icon: 'tb-header', studioId: 'page:header-create' },
  { id: 'insert-footer', label: '꼬리말', icon: 'tb-footer', studioId: 'page:footer-create' },
  { id: 'page-setup', label: '편집 용지', icon: 'tb-page-setup', studioId: 'page:setup', allowDialog: true },
  { id: 'ctrl-mark', label: '조판 부호', icon: 'tb-ctrl-mark', studioId: 'view:ctrl-mark' },
  { id: 'find-dialog', label: '찾기', icon: 'tb-find', studioId: 'edit:find', allowDialog: true },
  // 아래 셋은 studio에 명령이 없어 이 빌드에서 숨긴다(맞춤법·개인정보는 다음 단계, 메모 미지원).
  { id: 'spellcheck', label: '맞춤법', icon: 'tb-spell' },
  { id: 'risk-scan', label: '개인정보', icon: 'tb-privacy' },
  { id: 'memo', label: '메모', icon: 'tb-memo' },
  { id: 'undo', label: '되돌리기', icon: 'undo', studioId: 'edit:undo' },
  { id: 'redo', label: '다시 실행', icon: 'redo', studioId: 'edit:redo' },
];

/** 서식 막대 토글·맞춤·목록·들여쓰기(직접 실행, 대화상자 없음). */
export const HWP_FORMAT_TOGGLES: AppCommand[] = [
  { id: 'bold', label: '굵게', icon: 'bold', studioId: 'format:bold' },
  { id: 'italic', label: '기울임', icon: 'italic', studioId: 'format:italic' },
  { id: 'underline', label: '밑줄', icon: 'underline', studioId: 'format:underline' },
  { id: 'strike', label: '취소선', icon: 'strike', studioId: 'format:strikethrough' },
  { id: 'align-justify', label: '양쪽 정렬', icon: 'align-justify', studioId: 'format:align-justify' },
  { id: 'align-left', label: '왼쪽 정렬', icon: 'align-left', studioId: 'format:align-left' },
  { id: 'align-center', label: '가운데 정렬', icon: 'align-center', studioId: 'format:align-center' },
  { id: 'align-right', label: '오른쪽 정렬', icon: 'align-right', studioId: 'format:align-right' },
  { id: 'bullet', label: '글머리표', icon: 'bullet', studioId: 'format:toggle-bullet' },
  { id: 'numbering', label: '문단 번호', icon: 'numbering', studioId: 'format:toggle-numbering' },
  { id: 'indent-out', label: '내어쓰기', icon: 'indent-out', studioId: 'format:indent-decrease' },
  { id: 'indent-in', label: '들여쓰기', icon: 'indent-in', studioId: 'format:indent-increase' },
];

/** 서식 막대 값 상자·색(표시+대화상자 열기). */
export const HWP_FORMAT_VALUES: AppCommand[] = [
  { id: 'style', label: '스타일', icon: 'chevron', studioId: 'format:style-dialog', allowDialog: true },
  { id: 'font', label: '글꼴', icon: 'chevron', studioId: 'format:char-shape', allowDialog: true },
  { id: 'font-size', label: '글자 크기', icon: 'chevron', studioId: 'format:char-shape', allowDialog: true },
  { id: 'text-color', label: '글자 색', icon: 'text-color', studioId: 'format:char-shape', allowDialog: true },
  { id: 'highlight', label: '형광펜', icon: 'highlight', studioId: 'format:char-shape', allowDialog: true },
  { id: 'line-spacing', label: '줄 간격', icon: 'line-spacing', studioId: 'format:para-shape', allowDialog: true },
];

/** 네이티브 메뉴·단축키에서 오는 앱 명령 id → 처리기 분류. */
export const APP_MENU_IDS = [
  'app:save',
  'app:save-as',
  'app:new',
  'app:open',
  'app:close-tab',
  'app:print',
  'app:export',
  'app:export-pdf',
  'app:google-open',
  'app:google-upload',
  'app:google-sign-out',
  'undo',
  'redo',
  'copy',
  'paste',
  'find',
  'zoom-in',
  'zoom-out',
  'zoom-actual',
  'zoom-fit',
  'toggle-sidebar',
  'toggle-ai',
  'toggle-thumbs',
] as const;
