// node --test에서 앱 TS 모듈을 그대로 읽는 해결기: 확장자 없는 상대 경로(`.ts`)와
// 디렉터리 `index.ts`를 실제 파일로 연결한다.
// 시험 파일이 `register('./ts-resolve.mjs', import.meta.url)`로 먼저 등록한 뒤 동적 import로 쓴다.
// 저장소 코드는 건드리지 않는다.
import { existsSync, readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const fixturesDir = path.dirname(fileURLToPath(import.meta.url));
const appDir = path.resolve(fixturesDir, '..');
const tsReq = createRequire(path.join(appDir, 'package.json'));
// strip-only 모드(node 기본)가 못 읽는 문법(파라미터 속성 등)을 위해
// 앱에 든 typescript로 트랜스파일한다. 형 검사는 하지 않는다.
const ts = tsReq('typescript');

export async function resolve(specifier, context, next) {
  try {
    return await next(specifier, context);
  } catch (e) {
    const base = specifier.startsWith('.') && context.parentURL
      ? path.resolve(path.dirname(fileURLToPath(context.parentURL)), specifier)
      : null;
    if (base) {
      for (const cand of [`${base}.ts`, path.join(base, 'index.ts')]) {
        if (cand.endsWith('.ts') && existsSync(cand)) {
          return { url: pathToFileURL(cand).href, shortCircuit: true };
        }
      }
    }
    throw e;
  }
}

export async function load(url, context, next) {
  if (url.endsWith('.ts')) {
    const src = readFileSync(fileURLToPath(url), 'utf8');
    const out = ts.transpileModule(src, {
      compilerOptions: { module: ts.ModuleKind.ESNext, target: ts.ScriptTarget.ES2022 },
      fileName: fileURLToPath(url),
    });
    return { format: 'module', source: out.outputText, shortCircuit: true };
  }
  return next(url, context);
}
