// 문서 언어 판별(doc-lang.ts) 시험. 사용: cd apps/mobile && node --test fixtures/doc-lang.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const { detectDocLang } = await import(join(app, 'src/doc-lang.ts'));

// 언어마다 합성 문단 두 개(안내문 말투·신청서 말투). 실제 문서를 복사하지 않았다.
const DOCS = [
  ['ko', [
    '학부모 여러분께 알려 드립니다. 다음 주 화요일 오후 2시에 체육관에서 진로 설명회가 열립니다. 참여를 원하시면 담임 선생님께 신청서를 제출해 주세요. 감사합니다.',
    '이름과 연락처를 적어 주시고, 사용 목적을 간단히 적어 주세요. 접수는 이메일로도 받습니다. 처리 기간은 영업일 기준 사흘입니다.',
  ]],
  ['ja', [
    'お知らせ: 来月三日に体育館で進路説明会を行います。参加を希望する方は担任の先生まで申込書を提出してください。よろしくお願いいたします。',
    '申請書に氏名と連絡先をご記入のうえ、担当窓口へご提出ください。審査には三営業日ほどかかります。不明な点は事務局までお問い合わせください。',
  ]],
  ['zh-Hans', [
    '家长同志们请注意:下周二下午两点在学校体育馆举行升学说明会,愿意参加的请向班主任提交申请表,有问题可以随时联系教务处。谢谢大家!',
    '本人申请办理图书借阅证,现随表附上学生证复印件一份,请予审核。如需补充材料,我们会尽快与您联系。此项服务免费,办理时间为每周一至周五上午。',
  ]],
  ['zh-Hant', [
    '各位家長請注意:下週二下午兩點在學校體育館舉行升學說明會,願意參加的同學請向班導師遞交申請表,有問題請隨時與教務處聯繫。謝謝大家!',
    '本人申請辦理圖書借閱證,現隨表附上學生證影本一份,請予審核。如需補充資料,我們會盡快與您聯絡。此項服務免費,辦理時間為每週一至週五上午。',
  ]],
  ['en', [
    'Dear parents, the career information session will be held in the school gymnasium next Tuesday at two in the afternoon. If you would like to attend, please submit the application form to your homeroom teacher. Thank you for your cooperation.',
    'Application for a library card: fill in your name and contact details, and state the purpose of use. We also accept applications by email. Processing takes about three business days from the date we receive it.',
  ]],
  ['es', [
    'Estimados padres de familia: la charla de orientación será el martes que viene a las dos de la tarde en el gimnasio de la escuela. Si desea participar, entregue la solicitud al tutor de su hijo. La entrada es gratuita y el estacionamiento está abierto desde una hora antes. Los formularios están disponibles en la secretaría y también por correo electrónico.',
    'Solicitud de carné de la biblioteca: escriba su nombre y sus datos de contacto, e indique el propósito del uso. También aceptamos solicitudes por correo electrónico. El plazo de tramitación es de tres días hábiles desde la recepción. Para más información, consulte la página de la biblioteca o pregunte en el mostrador.',
  ]],
  ['fr', [
    'Chers parents, la réunion d’information sur l’orientation aura lieu mardi prochain à quatorze heures dans le gymnase du lycée. Si vous souhaitez participer, veuillez remettre le formulaire d’inscription au professeur principal. La participation est gratuite et le stationnement est ouvert dès une heure avant. Nous vous remercions de votre attention.',
    'Demande de carte de bibliothèque: veuillez indiquer vos nom et coordonnées, ainsi que le motif de la demande. Nous acceptons également les demandes par courriel. Le délai de traitement est d’environ trois jours ouvrés à compter de la réception; le suivi est disponible en ligne. Pour toute question, adressez-vous à l’accueil.',
  ]],
  ['de', [
    'Liebe Eltern, die Informationsveranstaltung zur Berufsorientierung findet am kommenden Dienstag um 14 Uhr in der Turnhalle der Schule statt. Wenn Sie teilnehmen möchten, reichen Sie das Anmeldeformular beim Klassenlehrer ein. Die Anmeldung ist auch per E-Mail möglich, und der Eintritt ist frei. Vielen Dank für Ihre Aufmerksamkeit.',
    'Antrag auf einen Bibliotheksausweis: bitte tragen Sie Name und Kontaktdaten ein und geben Sie den Verwendungszweck an. Wir nehmen Anträge auch per E-Mail entgegen. Die Bearbeitung dauert etwa drei Werktage nach dem Eingang; der Status ist online abrufbar. Bei Fragen wenden Sie sich an die Ausleihe oder schreiben Sie uns eine Nachricht.',
  ]],
  ['pt', [
    'Prezados pais e responsáveis: a palestra de orientação profissional será na próxima terça-feira, às duas da tarde, no ginásio da escola. Se vocês quiserem participar, entreguem o formulário de inscrição para o professor da turma. As inscrições são gratuitas e não é cobrada taxa; os formulários também podem ser pedidos por e-mail.',
    'Pedido de cartão da biblioteca: preencha o seu nome e os dados de contato e indique a finalidade do uso. Também aceitamos pedidos por e-mail; os formulários estão disponíveis no balcão e no site da escola. O prazo de análise é de cerca de três dias úteis. Se você tiver dúvidas, fale com a secretaria, pois os atendentes não respondem por este meio.',
  ]],
  ['vi', [
    'Kính gửi phụ huynh, nhà trường sẽ tổ chức buổi gặp gỡ hướng nghiệp vào thứ ba tuần sau tại nhà thi đấu của trường. Nếu quý vị muốn tham gia, vui lòng nộp đơn đăng ký cho giáo viên chủ nhiệm. Trân trọng thông báo!',
    'Đơn xin học bổng: đề nghị quý phụ huynh điền đầy đủ họ tên, số điện thoại và lý do đăng ký. Hồ sơ được nhận trực tuyến hoặc tại văn phòng trường. Cảm ơn quý vị đã hợp tác!',
  ]],
];

for (const [lang, texts] of DOCS) {
  for (const [i, text] of texts.entries()) {
    test(`${lang} 합성 문단 #${i + 1}은(는) ${lang}로 판별된다`, () => {
      assert.equal(detectDocLang(text), lang);
    });
  }
}

test('한국어가 우세한 한영 섞인 글은 ko', () => {
  const mixed = '안내: 이 프로그램은 교육지원금의 지원으로 운영됩니다. 참가를 원하시면 신청서를 작성해 주세요. For more information, please contact the school office by email. 감사합니다.';
  assert.equal(detectDocLang(mixed), 'ko');
});

test('한자가 많고 가나가 조금인 글은 ja', () => {
  const kanjiHeavy = '進路説明会・推薦入試対策講演会実施案内: 来週土曜日午後二時、第一会議室にて実施。参加希望の学生は申込書を提出すること。';
  assert.equal(detectDocLang(kanjiHeavy), 'ja');
});

test('숫자와 기호뿐인 글은 en', () => {
  assert.equal(detectDocLang('2026-11-24 09:30 ★ ◆ → (02) 123-4567 #3 --- 50% [1/2] ***'), 'en');
});

test('빈 글은 en', () => {
  assert.equal(detectDocLang(''), 'en');
});
