// 템플릿 목록과 채우기. 목록·파일은 공개 저장소에서 받고(Rust templates.rs) 모양은 템플릿이 정한다.
import { invoke } from '@tauri-apps/api/core';

import type { Tab } from './tabs';

export interface TemplateFile {
  path: string;
  sha256: string;
}

export interface Slot {
  name: string;
  label: string;
  type: 'text' | 'lines' | 'rows' | 'chart';
  sample?: unknown;
  [key: string]: unknown;
}

export interface Template {
  id: string;
  kind: string;
  /** 같은 내용의 다른 모양을 묶는 이름. */
  family: string;
  title: string;
  theme: string;
  note: string;
  formats: Array<'pptx' | 'docx' | 'hwpx' | 'xlsx'>;
  words: string[];
  questions: Array<{ label: string; hint: string; tall?: boolean }>;
  file: TemplateFile;
  slots: TemplateFile;
  previews: TemplateFile[];
}

export interface Catalog {
  version: number;
  kinds: Array<{ id: string; label: string }>;
  templates: Template[];
}

/** 이 앱이 읽을 수 있는 목록의 판. 더 새로운 판은 앱을 올려야 쓴다. */
const VERSION = 1;

let loading: Promise<Catalog | null> | null = null;

/** 목록. 인터넷도 받아 둔 것도 없으면 null이고, 다음에 부르면 다시 받는다. */
export function catalog(): Promise<Catalog | null> {
  loading ??= invoke<string>('templates_catalog')
    .then((text) => {
      const list = JSON.parse(text) as Catalog;
      return list.version === VERSION && list.templates.length ? list : null;
    })
    .catch(() => null)
    .then((list) => {
      if (!list) loading = null;
      return list;
    });
  return loading;
}

export const fileBytes = async (file: TemplateFile): Promise<Uint8Array<ArrayBuffer>> =>
  new Uint8Array(await invoke<ArrayBuffer>('template_file', { path: file.path, sha256: file.sha256 }));

const pictures = new Map<string, Promise<string>>();

/** 미리 보기 그림의 주소. */
export function picture(file: TemplateFile): Promise<string> {
  let url = pictures.get(file.sha256);
  if (!url) {
    url = fileBytes(file).then((bytes) => URL.createObjectURL(new Blob([bytes], { type: 'image/jpeg' })));
    url.catch(() => pictures.delete(file.sha256));
    pictures.set(file.sha256, url);
  }
  return url;
}

/** 이름·종류·낱말로 찾는다. 낱말을 모두 가진 것만. */
export function findTemplates(list: Template[], kind: string, query: string): Template[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return list.filter((one) => {
    if (kind && one.kind !== kind) return false;
    const text = [one.title, one.theme, one.note, ...one.words, ...one.formats].join(' ').toLowerCase();
    return words.every((word) => text.includes(word));
  });
}

/** 거르는 기준. 빈 값은 가리지 않는다. */
export interface Filter {
  kind: string;
  format: string;
  theme: string;
  query: string;
}

export interface Group {
  /** 카드에 보일 모양. 카드마다 다음 모양을 보여 한 화면에서 여러 모양이 보이게 한다. */
  first: Template;
  /** 거른 뒤 남은 모양의 수. */
  count: number;
}

/** 거른 뒤 같은 서식의 여러 모양을 카드 하나로 묶는다. */
export function groupTemplates(list: Template[], filter: Filter): Group[] {
  const groups = new Map<string, Template[]>();
  for (const one of findTemplates(list, filter.kind, filter.query)) {
    if (filter.format && !one.formats.some((f) => f === filter.format)) continue;
    if (filter.theme && one.theme !== filter.theme) continue;
    const group = groups.get(one.family);
    if (group) group.push(one);
    else groups.set(one.family, [one]);
  }
  return [...groups.values()].map((same, i) => ({ first: same[i % same.length], count: same.length }));
}

/** 고를 수 있는 모양의 이름. 여러 서식에 두루 있는 것이 먼저이고, 한 서식에만 있는 것은 그것만 남았을 때 보인다. */
export function themesOf(list: Template[], filter: Filter): string[] {
  const families = new Map<string, Set<string>>();
  for (const one of findTemplates(list, filter.kind, '')) {
    if (filter.format && !one.formats.some((f) => f === filter.format)) continue;
    families.set(one.theme, (families.get(one.theme) ?? new Set()).add(one.family));
  }
  const all = [...families.keys()];
  const shared = all.filter((theme) => (families.get(theme)?.size ?? 0) > 1);
  return shared.length ? shared : all;
}

/** AI에게 보내는 첫 말. 비운 답은 적지 않는다. */
export function requestText(template: Template, answers: string[]): string {
  const given = template.questions
    .map((q, i) => [q.label, answers[i]?.trim().replace(/\s*\n\s*/g, ' / ') ?? ''] as const)
    .filter(([, answer]) => answer);
  return [`이 템플릿(${template.title})의 내용을 채워 줘.`, ...given.map(([label, answer]) => `${label} ${answer}`)].join('\n');
}

interface Filled {
  b64: string | null;
  problems: string[];
}

/** 템플릿에서 연 문서 하나의 채우기. 받은 값을 모아 두어 틀린 칸만 다시 받을 수 있다. */
export class TemplateFill {
  private values: Record<string, unknown> = {};
  private seq: string | null = null;

  private readonly template: Template;
  private readonly slots: Slot[];
  private readonly format: string;

  private constructor(template: Template, slots: Slot[], format: string) {
    this.template = template;
    this.slots = slots;
    this.format = format;
  }

  static async open(template: Template, format: string): Promise<TemplateFill> {
    const slots = JSON.parse(new TextDecoder().decode(await fileBytes(template.slots))) as Slot[];
    return new TemplateFill(template, slots, format);
  }

  /** AI에게 주는 칸 설명. */
  describe(): Record<string, unknown> {
    return {
      template: this.template.title,
      howTo: 'Give a value for every slot. samples only show what belongs there: never copy their facts. '
        + 'max is the number of characters that fit, stay well below it. Use only facts from the user and the documents, '
        + 'and write exactly [확인] for a fact nobody gave (in a template never [[...]]). Numbers in the text, the chart and the table must agree.',
      slots: this.slots.map(({ part: _part, width: _width, drawn: _drawn, ...slot }) =>
        slot.type === 'chart' && Number(slot.series) > 1
          ? { ...slot, note: 'The series are stacked into one bar: they must be parts of one total, in the same unit. With a single measure, split it (the starting amount and the increase).' }
          : slot),
    };
  }

  private async call(values: Record<string, unknown> | null): Promise<{ bytes: Uint8Array | null; problems: string[] }> {
    const { path, sha256 } = this.template.file;
    const { b64, problems } = await invoke<Filled>('template_fill', {
      path, sha256, slots: this.slots, values, format: this.format,
    });
    return { bytes: b64 === null ? null : Uint8Array.from(atob(b64), (c) => c.charCodeAt(0)), problems };
  }

  /** 칸마다 무엇을 적을지 적어 둔 빈 양식. */
  async blank(): Promise<Uint8Array> {
    const { bytes } = await this.call(null);
    if (!bytes) throw new Error('blank');
    return bytes;
  }

  fill(values: Record<string, unknown>): Promise<{ bytes: Uint8Array | null; problems: string[] }> {
    Object.assign(this.values, values);
    return this.call(this.values);
  }

  /** 다 채운 뒤의 편집 번호를 적어 둔다. */
  async done(tab: Tab): Promise<void> {
    this.seq = tab.editor.draftSeq?.() ?? null;
  }

  /** 마지막으로 채운 뒤 사람이나 AI가 고쳤는지. */
  edited(tab: Tab): boolean {
    return this.seq !== null && tab.editor.draftSeq?.() !== this.seq;
  }
}

const fills = new Map<string, TemplateFill>();
export const templateOf = (docId: string): TemplateFill | null => fills.get(docId) ?? null;
export const rememberTemplate = (docId: string, fill: TemplateFill): void => void fills.set(docId, fill);
