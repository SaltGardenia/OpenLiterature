import { useEffect, useRef } from 'react'
import Icon from '../Icon'
import { demoTranslate } from '../agent/engine'
import { formatBytes, formatStamp } from '../data'
import { useDemo } from '../state'

const TARGETS = [
  { code: 'zh-CN', zh: '简体中文', en: 'Simplified Chinese' },
  { code: 'zh-TW', zh: '繁体中文', en: 'Traditional Chinese' },
  { code: 'en', zh: '英语', en: 'English' },
  { code: 'ja', zh: '日语', en: 'Japanese' },
  { code: 'ko', zh: '韩语', en: 'Korean' },
  { code: 'de', zh: '德语', en: 'German' },
  { code: 'fr', zh: '法语', en: 'French' },
  { code: 'es', zh: '西班牙语', en: 'Spanish' },
  { code: 'ru', zh: '俄语', en: 'Russian' },
]

const SAMPLE_TEXT =
  'The dominant sequence transduction models are based on complex recurrent or convolutional neural networks in an encoder-decoder configuration.'

const LAYOUTS = [
  { id: 'side', zh: '左右对照', en: 'Side by side' },
  { id: 'alternate', zh: '上下交替', en: 'Page by page' },
]

const FILE_MODES = [
  { id: 'both', zh: '双语 + 纯译', en: 'Bilingual + translated' },
  { id: 'bilingual', zh: '仅双语', en: 'Bilingual only' },
  { id: 'mono', zh: '仅纯译', en: 'Translated only' },
]

const C = {
  page: { display: 'flex', flexDirection: 'column', height: '100%', minHeight: 0, background: 'var(--bg, #f5f5f8)' },
  head: { display: 'flex', alignItems: 'flex-end', gap: 20, padding: '18px 22px 12px', flexWrap: 'wrap', flex: 'none' },
  headMain: { display: 'flex', flexDirection: 'column', gap: 4, minWidth: 340, maxWidth: 760 },
  eyebrow: {
    margin: 0,
    color: 'var(--accent, #2f6fdd)',
    fontFamily: 'var(--mono, "Lilex", ui-monospace, monospace)',
    fontSize: 11.1,
    letterSpacing: '0.09em',
    textTransform: 'uppercase',
  },
  title: { margin: 0, color: 'var(--text-strong, #141418)', fontSize: 26, lineHeight: 1.2, fontWeight: 600 },
  sub: { margin: 0, color: 'var(--muted, #6e6e78)', fontSize: 13.7, lineHeight: 1.55 },
  actions: { marginLeft: 'auto', display: 'flex', alignItems: 'center', gap: 7, flexWrap: 'wrap' },
  grid: {
    flex: 1,
    minHeight: 0,
    overflowY: 'auto',
    display: 'grid',
    gridTemplateColumns: 'minmax(0, 1.05fr) minmax(0, 0.95fr)',
    gap: 16,
    alignItems: 'start',
    padding: '0 22px 28px',
  },
  stack: { display: 'flex', flexDirection: 'column', gap: 14, minWidth: 0 },
  card: {
    display: 'flex',
    flexDirection: 'column',
    gap: 12,
    minWidth: 0,
    padding: '14px 16px',
    border: '1px solid var(--border, #d9d9e0)',
    borderRadius: 10,
    background: 'var(--panel, #fbfbfc)',
  },
  cardHead: { display: 'flex', alignItems: 'flex-start', justifyContent: 'space-between', gap: 12 },
  cardTitle: { margin: 0, color: 'var(--text-strong, #141418)', fontSize: 13, fontWeight: 600 },
  cardSub: { margin: '4px 0 0', color: 'var(--muted, #6e6e78)', fontSize: 12.4, lineHeight: 1.55 },
  small: { color: 'var(--muted, #6e6e78)', fontSize: 11.7, lineHeight: 1.5 },
  hint: { color: 'var(--muted, #6e6e78)', fontSize: 11.7, lineHeight: 1.5 },
  hintWarn: { color: 'var(--yellow, #9a7417)', fontSize: 11.7, lineHeight: 1.5 },
  field: { display: 'flex', flexDirection: 'column', gap: 6, color: 'var(--text, #33333a)', fontSize: 13 },
  fieldLabel: { color: 'var(--text-strong, #141418)', fontSize: 13, fontWeight: 500 },
  input: {
    width: '100%',
    minHeight: 30,
    padding: '7px 9px',
    border: '1px solid var(--border, #d9d9e0)',
    borderRadius: 6,
    background: 'var(--elevated, #ffffff)',
    color: 'var(--text, #33333a)',
    fontSize: 13.7,
    lineHeight: 1.55,
    resize: 'vertical',
  },
  chipGrid: { display: 'flex', flexWrap: 'wrap', gap: 6 },
  choiceList: { display: 'flex', flexDirection: 'column', gap: 8 },
  choice: {
    display: 'flex',
    alignItems: 'center',
    gap: 10,
    width: '100%',
    padding: '10px 11px',
    border: '1px solid var(--border, #d9d9e0)',
    borderRadius: 8,
    background: 'var(--elevated, #ffffff)',
    color: 'var(--text, #33333a)',
    textAlign: 'left',
  },
  choiceActive: { borderColor: 'var(--accent, #2f6fdd)', background: 'var(--accent-soft, #e7effc)' },
  choiceIcon: {
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    flex: 'none',
    width: 27,
    height: 27,
    borderRadius: 7,
    background: 'var(--panel-alt, #f0f0f3)',
    color: 'var(--accent, #2f6fdd)',
  },
  choiceCopy: { display: 'flex', flexDirection: 'column', gap: 2, flex: 1, minWidth: 0 },
  choiceTitle: { color: 'var(--text-strong, #141418)', fontSize: 14.3, fontWeight: 600 },
  serviceFoot: {
    display: 'flex',
    alignItems: 'center',
    gap: 10,
    paddingTop: 2,
    color: 'var(--faint, #9b9ba5)',
    fontSize: 11.1,
    lineHeight: 1.5,
  },
  sourceStrip: {
    display: 'flex',
    alignItems: 'center',
    gap: 9,
    padding: '9px 10px',
    border: '1px solid var(--border-soft, #e9e9ef)',
    borderRadius: 7,
    background: 'var(--panel-alt, #f0f0f3)',
    color: 'var(--accent, #2f6fdd)',
  },
  sourceCopy: { display: 'flex', flexDirection: 'column', gap: 1, flex: 1, minWidth: 0, color: 'var(--text, #33333a)' },
  sourceTitle: {
    overflow: 'hidden',
    color: 'var(--text-strong, #141418)',
    fontSize: 13,
    fontWeight: 600,
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  sourceMeta: {
    overflow: 'hidden',
    color: 'var(--faint, #9b9ba5)',
    fontFamily: 'var(--mono, "Lilex", ui-monospace, monospace)',
    fontSize: 10.4,
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  switchList: { display: 'flex', flexDirection: 'column', gap: 10 },
  switchField: { display: 'flex', alignItems: 'center', gap: 12 },
  switchCopy: { display: 'flex', flexDirection: 'column', gap: 1, flex: 1, minWidth: 0 },
  switchCopyTitle: { color: 'var(--text-strong, #141418)', fontSize: 13.7, fontWeight: 500 },
  progressHead: {
    display: 'flex',
    alignItems: 'baseline',
    justifyContent: 'space-between',
    gap: 10,
    color: 'var(--muted, #6e6e78)',
    fontSize: 12.4,
  },
  progressTrack: {
    height: 8,
    borderRadius: 99,
    background: 'var(--panel-alt, #f0f0f3)',
    overflow: 'hidden',
  },
  progressFill: {
    display: 'block',
    height: '100%',
    borderRadius: 99,
    background: 'var(--accent, #2f6fdd)',
    transition: 'width 0.15s linear',
  },
  runActions: { display: 'flex', alignItems: 'center', gap: 8, flexWrap: 'wrap' },
  resultCard: {
    display: 'flex',
    flexDirection: 'column',
    gap: 9,
    padding: '11px 12px',
    borderRadius: 8,
  },
  resultHead: { display: 'flex', alignItems: 'center', gap: 8, flexWrap: 'wrap', color: 'var(--green, #35894a)', fontSize: 11.7 },
  resultMeta: { color: 'var(--muted, #6e6e78)', fontSize: 11.1 },
  fileList: { display: 'flex', flexDirection: 'column', gap: 6, margin: 0, padding: 0, listStyle: 'none' },
  fileRow: {
    display: 'flex',
    alignItems: 'center',
    gap: 9,
    padding: '8px 9px',
    border: '1px solid var(--border-soft, #e9e9ef)',
    borderRadius: 7,
    background: 'var(--elevated, #ffffff)',
  },
  fileMeta: { display: 'flex', flexDirection: 'column', gap: 1, flex: 1, minWidth: 0 },
  fileName: { color: 'var(--text-strong, #141418)', fontSize: 13, fontWeight: 600 },
  fileSub: { color: 'var(--faint, #9b9ba5)', fontSize: 11.1 },
  sample: { display: 'grid', gap: 8 },
  samplePane: {
    display: 'flex',
    flexDirection: 'column',
    gap: 6,
    padding: '11px 12px',
    border: '1px solid var(--border-soft, #e9e9ef)',
    borderRadius: 7,
    background: 'var(--elevated, #ffffff)',
  },
  samplePaneTranslated: {
    borderColor: 'var(--accent-soft, #dbe8fb)',
    background: 'var(--accent-soft, #e7effc)',
  },
  sampleLabel: {
    display: 'block',
    overflow: 'hidden',
    color: 'var(--faint, #9b9ba5)',
    fontFamily: 'var(--mono, "Lilex", ui-monospace, monospace)',
    fontSize: 10.4,
    letterSpacing: '0.06em',
    textOverflow: 'ellipsis',
    textTransform: 'uppercase',
    whiteSpace: 'nowrap',
  },
  sampleText: { margin: 0, color: 'var(--text, #33333a)', fontSize: 12.4, lineHeight: 1.7 },
  sampleFoot: {
    display: 'flex',
    alignItems: 'center',
    gap: 6,
    color: 'var(--faint, #9b9ba5)',
    fontSize: 11.1,
    lineHeight: 1.5,
  },
  empty: {
    display: 'flex',
    flexDirection: 'column',
    alignItems: 'center',
    justifyContent: 'center',
    gap: 6,
    padding: '20px 12px',
    color: 'var(--faint, #9b9ba5)',
    textAlign: 'center',
  },
}

function patchFull(dispatch, patch) {
  dispatch({ type: 'SET_TRANSLATION', scope: 'full', mode: 'full', patch })
}

function targetLabel(code, t) {
  const target = TARGETS.find((entry) => entry.code === code) || TARGETS[0]
  return t(target.zh, target.en)
}

function Card({ children }) {
  return (
    <section className="app-card" style={C.card}>
      {children}
    </section>
  )
}

function CardHead({ title, sub, right }) {
  return (
    <div className="app-card-head" style={C.cardHead}>
      <div style={{ minWidth: 0 }}>
        <h2 className="app-card-title" style={C.cardTitle}>{title}</h2>
        {sub && <p className="app-card-sub" style={C.cardSub}>{sub}</p>}
      </div>
      {right}
    </div>
  )
}

function Choice({ active, onClick, disabled = false, children, style }) {
  return (
    <button
      type="button"
      className={`app-pill app-choice-pill ${active ? 'active' : ''}`}
      aria-pressed={active}
      disabled={disabled}
      style={{ height: 27, fontSize: 12.4, ...style }}
      onClick={onClick}
    >
      {active && <Icon name="check" size={9} />}
      {children}
    </button>
  )
}

function Switch({ checked, onToggle, label, hint }) {
  return (
    <label className="app-switch-field" style={C.switchField}>
      <span className="app-switch-copy" style={C.switchCopy}>
        <b style={C.switchCopyTitle}>{label}</b>
        {hint && <small style={C.small}>{hint}</small>}
      </span>
      <input
        type="checkbox"
        className="app-switch"
        checked={checked}
        aria-label={label}
        onChange={() => onToggle()}
      />
    </label>
  )
}

export default function FullTranslatePage() {
  const { state, dispatch, itemMap, t } = useDemo()
  const full = state.translations.full
  const progressRef = useRef(full.progress || 0)
  const runMetaRef = useRef(null)
  const tRef = useRef(t)
  tRef.current = t
  progressRef.current = full.progress || 0

  const activeTab = state.tabs.find((tab) => tab.id === state.activeId)
  const sourceItem =
    (activeTab?.key ? itemMap.get(activeTab.key) : null) ||
    itemMap.get(state.selectedId) ||
    state.items.find((item) => item.files?.some((file) => file.kind === 'pdf')) ||
    state.items[0]
  const pdfFile = sourceItem?.files?.find((file) => file.kind === 'pdf')
  const sourceStem = (pdfFile?.name || sourceItem?.title || 'paper.pdf').replace(/\.pdf$/i, '')
  const pageCount = Math.max(1, sourceItem?.pageCount || sourceItem?.demoPages || 1)
  const target = targetLabel(full.target, t)
  const selectedService = full.service === 'youyayi'
  const running = full.status === 'running'
  const done = full.status === 'done' && Boolean(full.result)

  function buildRunMeta() {
    const baseSize = pdfFile?.size || 2_200_000
    const files = []
    if (full.files === 'both' || full.files === 'bilingual') {
      files.push({
        id: 'bilingual',
        name: `${sourceStem}-双语.pdf`,
        sizeLabel: formatBytes(Math.round(baseSize * 1.35)),
        layout: full.layout,
      })
    }
    if (full.files === 'both' || full.files === 'mono') {
      files.push({
        id: 'mono',
        name: `${sourceStem}-中文.pdf`,
        sizeLabel: formatBytes(Math.round(baseSize * 0.8)),
        layout: full.layout,
      })
    }
    return {
      files,
      pages: pageCount,
      target: full.target,
      targetLabel: targetLabel(full.target, tRef.current),
      sourceTitle: sourceItem?.title || tRef.current('当前 PDF', 'Current PDF'),
      layout: full.layout,
      openWhenDone: full.openWhenDone,
    }
  }

  useEffect(() => {
    if (full.status !== 'running') return undefined
    if (!runMetaRef.current) runMetaRef.current = buildRunMeta()
    const timer = setInterval(() => {
      const meta = runMetaRef.current
      const next = Math.min(100, progressRef.current + 3)
      progressRef.current = next
      const translate = tRef.current
      let phase = translate('解析版式', 'Parsing layout')
      if (next >= 8 && next < 76) {
        const page = Math.min(meta.pages, Math.max(1, Math.ceil(((next - 8) / 68) * meta.pages)))
        phase = translate(`翻译第 ${page}/${meta.pages} 页`, `Translating page ${page}/${meta.pages}`)
      } else if (next >= 76 && next < 90) {
        phase = translate('重新排版', 'Re-laying out')
      } else if (next >= 90 && next < 100) {
        phase = translate('生成 PDF', 'Building PDF')
      }

      if (next >= 100) {
        clearInterval(timer)
        const result = {
          files: meta.files,
          pages: meta.pages,
          target: meta.target,
          finishedAt: Date.now(),
          sourceTitle: meta.sourceTitle,
        }
        patchFull(dispatch, {
          status: 'done',
          progress: 100,
          phase: translate('完成', 'Done'),
          result,
        })
        if (meta.openWhenDone) {
          dispatch({
            type: 'NOTICE',
            text: translate('翻译完成，已按设置打开译文（演示）', 'Translation finished; opened the result as configured (demo)'),
            kind: 'success',
          })
        }
      } else {
        patchFull(dispatch, { status: 'running', progress: next, phase })
      }
    }, 150)
    return () => clearInterval(timer)
  }, [full.status]) // eslint-disable-line react-hooks/exhaustive-deps

  function chooseService() {
    if (running) return
    runMetaRef.current = null
    progressRef.current = 0
    patchFull(dispatch, {
      service: 'youyayi',
      status: 'idle',
      progress: 0,
      phase: '',
      result: null,
    })
  }

  function clearService() {
    if (running) return
    runMetaRef.current = null
    progressRef.current = 0
    patchFull(dispatch, { service: 'none', status: 'idle', progress: 0, phase: '', result: null })
  }

  function start() {
    if (!selectedService || running) return
    const meta = buildRunMeta()
    runMetaRef.current = meta
    progressRef.current = 0
    patchFull(dispatch, {
      status: 'running',
      progress: 0,
      phase: t('解析版式', 'Parsing layout'),
      result: null,
    })
  }

  function reset() {
    runMetaRef.current = null
    progressRef.current = 0
    patchFull(dispatch, { status: 'idle', progress: 0, phase: '', result: null })
  }

  function openFile(file) {
    dispatch({
      type: 'NOTICE',
      text: t(
        `演示环境不提供真实文件下载；桌面版会把「${file.name}」写入条目文件夹。`,
        `The demo does not provide a real download; the desktop app writes “${file.name}” to the item folder.`,
      ),
      kind: 'info',
    })
  }

  const progress = full.progress || 0
  const phase = full.phase || t('等待开始', 'Waiting to start')
  const sourceSize = pdfFile?.size ? formatBytes(pdfFile.size) : ''
  const statusLabel = running
    ? t('进行中', 'In progress')
    : done
      ? t('已完成', 'Completed')
      : t('未开始', 'Not started')
  const statusColor = running ? '#2f6fdd' : done ? '#35894a' : '#9b9ba5'
  const serviceColor = selectedService ? '#2f6fdd' : '#9a7417'
  const sampleTargetLabel = full.target === 'zh-CN' ? target : t('演示样张', 'Demo sample')
  const layoutLabel = t(
    LAYOUTS.find((entry) => entry.id === full.layout)?.zh || '左右对照',
    LAYOUTS.find((entry) => entry.id === full.layout)?.en || 'Side by side',
  )

  return (
    <div className="app-page app-full-translate-page" style={C.page}>
      <header className="app-page-head" style={C.head}>
        <div className="app-page-head-main" style={C.headMain}>
          <p className="app-eyebrow" style={C.eyebrow}>YOUYATRANSLATE</p>
          <h1 className="app-page-title" style={C.title}>{t('全篇翻译', 'Whole-document translation')}</h1>
          <p className="app-page-sub" style={C.sub}>
            {t(
              '逐页保留原文版式，生成双语对照 PDF；打开 PDF 时不会自动开始。',
              'Keeps the original page layout and produces a bilingual PDF. Nothing starts when a PDF is opened.',
            )}
          </p>
        </div>
        <div className="app-page-actions" style={C.actions}>
          <span
            className="app-pill"
            style={{ color: serviceColor, borderColor: `${serviceColor}55`, background: `${serviceColor}14` }}
          >
            <Icon name="book-open" size={9} />
            {selectedService ? t('有鸭译 YouyaYi', 'YouyaYi') : t('未选择服务', 'No service')}
          </span>
          <span className="app-pill">{target}</span>
        </div>
      </header>

      <div className="app-translate-grid" style={C.grid}>
        <div className="app-stack" style={C.stack}>
          <Card>
            <CardHead
              title={t('翻译服务', 'Translation service')}
              sub={t(
                '全篇翻译固定使用有鸭译，仅此一项服务；默认未选择，需要你明确点选。',
                'Whole-document translation uses YouyaYi only. Nothing is selected until you choose it.',
              )}
              right={<span className="app-pill small">{t('唯一服务', 'Only service')}</span>}
            />

            <div className="app-choice-list" style={C.choiceList}>
              <button
                type="button"
                className={`app-choice ${selectedService ? 'active' : ''}`}
                aria-pressed={selectedService}
                disabled={running}
                style={{ ...C.choice, ...(selectedService ? C.choiceActive : {}) }}
                onClick={chooseService}
              >
                <span className="app-choice-icon" style={C.choiceIcon}>
                  <Icon name="book-open" size={12} />
                </span>
                <span className="app-choice-copy" style={C.choiceCopy}>
                  <b style={C.choiceTitle}>{t('有鸭译 YouyaYi', 'YouyaYi')}</b>
                  <small style={C.small}>
                    {t(
                      '逐页保留原文版式，译文与原文对照排版，生成双语对照 PDF。',
                      'Parses each page, lays out source and translation together, and builds a bilingual PDF.',
                    )}
                  </small>
                </span>
                {selectedService && <Icon name="check" size={11} />}
              </button>
            </div>

            <div className="app-service-foot" style={C.serviceFoot}>
              <span style={{ flex: 1, minWidth: 0 }}>
                {t(
                  '切换服务只影响之后启动的任务；不会在启动应用或打开 PDF 时自动翻译。',
                  'Changing the service affects future jobs only; nothing is translated on launch or when a PDF opens.',
                )}
              </span>
              {selectedService && !running && (
                <button type="button" className="app-btn ghost" onClick={clearService}>
                  {t('清除选择', 'Clear selection')}
                </button>
              )}
            </div>

            <div className="app-source-strip" style={C.sourceStrip}>
              <Icon name="file-text" size={13} />
              <div className="app-source-copy" style={C.sourceCopy}>
                <b style={C.sourceTitle}>{sourceItem?.title || t('未选择条目', 'No item selected')}</b>
                <small style={C.sourceMeta}>
                  {pdfFile?.name || t('没有 PDF 文件', 'No PDF file')}
                  {sourceSize ? ` · ${sourceSize}` : ''}
                  {' · '}
                  {t(`${pageCount} 页`, `${pageCount} pages`)}
                </small>
              </div>
              <span className="app-pill small" style={{ height: 21, fontSize: 11.1 }}>{t('源文件', 'Source')}</span>
            </div>
          </Card>

          <Card>
            <CardHead
              title={t('输出与版式', 'Output and layout')}
              sub={t(
                '译文写入条目文件夹；文件名以原 PDF 名为基础，不会覆盖原文件。',
                'Results go to the item folder; names are based on the original PDF and never overwrite it.',
              )}
            />

            <div className="app-field" style={C.field}>
              <span style={C.fieldLabel}>{t('目标语言', 'Target language')}</span>
              <div className="app-chip-grid" style={C.chipGrid}>
                {TARGETS.map((entry) => (
                  <Choice
                    key={entry.code}
                    active={full.target === entry.code}
                    onClick={() => patchFull(dispatch, { target: entry.code })}
                  >
                    {t(entry.zh, entry.en)}
                  </Choice>
                ))}
              </div>
            </div>

            <div className="app-field" style={C.field}>
              <span style={C.fieldLabel}>{t('对照版式', 'Comparison layout')}</span>
              <div className="app-inline-choices" style={C.chipGrid}>
                {LAYOUTS.map((entry) => (
                  <Choice
                    key={entry.id}
                    active={full.layout === entry.id}
                    onClick={() => patchFull(dispatch, { layout: entry.id })}
                  >
                    {t(entry.zh, entry.en)}
                  </Choice>
                ))}
              </div>
            </div>

            <div className="app-field" style={C.field}>
              <span style={C.fieldLabel}>{t('输出文件', 'Output files')}</span>
              <div className="app-inline-choices" style={C.chipGrid}>
                {FILE_MODES.map((entry) => (
                  <Choice
                    key={entry.id}
                    active={full.files === entry.id}
                    onClick={() => patchFull(dispatch, { files: entry.id })}
                  >
                    {t(entry.zh, entry.en)}
                  </Choice>
                ))}
              </div>
            </div>

            <div className="app-switch-list" style={C.switchList}>
              <Switch
                checked={full.skipReferences}
                onToggle={() => patchFull(dispatch, { skipReferences: !full.skipReferences })}
                label={t('跳过参考文献', 'Skip references')}
                hint={t('保留参考文献原样，节省页数与额度', 'Keep the reference list as-is to save pages and quota')}
              />
              <Switch
                checked={full.openWhenDone}
                onToggle={() => patchFull(dispatch, { openWhenDone: !full.openWhenDone })}
                label={t('完成后打开', 'Open when done')}
                hint={t('任务完成后自动打开译文（演示提示）', 'Open the result after the job finishes (demo notice)')}
              />
            </div>
          </Card>

          <Card>
            <CardHead
              title={t('高级设置', 'Advanced')}
              sub={t('附加要求只影响译文风格，不会改变版式。', 'Extra instructions change wording only, not the layout.')}
            />

            <label className="app-field" style={C.field}>
              <span style={C.fieldLabel}>{t('附加 prompt', 'Additional prompt')}</span>
              <textarea
                rows={3}
                style={C.input}
                value={full.prompt}
                placeholder={t(
                  '可选：例如「术语参考机器学习领域惯用译法，公式保持原样」',
                  'Optional, e.g. “Use standard ML terminology and keep formulas unchanged”',
                )}
                onChange={(event) => patchFull(dispatch, { prompt: event.target.value })}
              />
            </label>

            <label className="app-field" style={C.field}>
              <span style={C.fieldLabel}>{t('术语表', 'Glossary')}</span>
              <textarea
                rows={4}
                style={C.input}
                value={full.glossary}
                placeholder={t(
                  '每行一条，例如：attention=注意力\ntransformer=变换器',
                  'One pair per line, e.g. attention=attention mechanism\ntransformer=Transformer',
                )}
                onChange={(event) => patchFull(dispatch, { glossary: event.target.value })}
              />
              <small style={C.small}>
                {t(
                  '每行使用「原文=译文」，匹配到的术语会优先采用。',
                  'Use “source=target” per line; matching terms take priority.',
                )}
              </small>
            </label>
          </Card>
        </div>

        <div className="app-stack" style={C.stack}>
          <Card>
            <CardHead
              title={t('翻译进度', 'Translation progress')}
              sub={t(
                '演示按页模拟进度；桌面版会真实解析 PDF、逐页翻译并重新排版。',
                'The demo simulates page progress; the desktop app parses, translates and re-lays out the real PDF.',
              )}
              right={
                <span
                  className="app-pill"
                  style={{ color: statusColor, borderColor: `${statusColor}55`, background: `${statusColor}14` }}
                >
                  {statusLabel}
                </span>
              }
            />

            <div className="app-progress-head" style={C.progressHead}>
              <span>{phase}</span>
              <b style={{ color: 'var(--text-strong, #141418)' }}>{Math.round(progress)}%</b>
            </div>
            <div
              className={`app-progress ${running ? 'running' : ''} ${done ? 'done' : ''}`}
              style={C.progressTrack}
              role="progressbar"
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={Math.round(progress)}
            >
              <span style={{ ...C.progressFill, width: `${progress}%` }} />
            </div>

            <div className="app-run-actions" style={C.runActions}>
              <button
                type="button"
                className="app-btn primary"
                disabled={!selectedService || running}
                onClick={start}
              >
                <Icon name={done ? 'refresh' : 'book-open'} size={10} />
                {running
                  ? t('正在翻译…', 'Translating…')
                  : done
                    ? t('重新翻译', 'Translate again')
                    : t('开始翻译', 'Start translation')}
              </button>
              {done && (
                <button type="button" className="app-btn ghost" onClick={reset}>
                  {t('重置', 'Reset')}
                </button>
              )}
              <span className={`app-hint ${!selectedService ? 'warning' : ''}`} style={!selectedService ? C.hintWarn : C.hint}>
                {selectedService
                  ? t('任务只影响这一次翻译，不会修改原 PDF。', 'This job never modifies the original PDF.')
                  : t('请先选择有鸭译服务', 'Select the YouyaYi service first')}
              </span>
            </div>

            {done && full.result && (
              <div className="app-result-card" style={C.resultCard}>
                <div className="app-result-head" style={C.resultHead}>
                  <Icon name="check" size={11} />
                  <b>{t('翻译完成', 'Translation finished')}</b>
                  <span style={C.resultMeta}>
                    {full.result.pages} {t('页', 'pages')} · {targetLabel(full.result.target, t)}
                  </span>
                  <em style={{ marginLeft: 'auto', fontStyle: 'normal', color: 'var(--faint, #9b9ba5)', fontSize: 11.1 }}>
                    {formatStamp(full.result.finishedAt)}
                  </em>
                </div>
                <ul className="app-file-list" style={C.fileList}>
                  {full.result.files.map((file) => (
                    <li key={file.id} style={C.fileRow}>
                      <Icon name="file-text" size={12} className="app-red-icon" />
                      <div style={C.fileMeta}>
                        <b style={C.fileName}>{file.name}</b>
                        <small style={C.fileSub}>
                          {file.sizeLabel} ·{' '}
                          {file.id === 'bilingual' ? t('双语对照', 'Bilingual') : t('纯译文', 'Translated only')}
                        </small>
                      </div>
                      <button type="button" className="app-btn ghost" onClick={() => openFile(file)}>
                        <Icon name="external-link" size={9} />
                        {t('打开文件', 'Open file')}
                      </button>
                    </li>
                  ))}
                </ul>
                <p style={C.small}>
                  {t(
                    '演示环境不提供真实文件下载；桌面版会写入条目文件夹，且不会覆盖原 PDF。',
                    'The demo does not produce real downloads; the desktop app writes these into the item folder without touching the original PDF.',
                  )}
                </p>
              </div>
            )}

            {!running && !done && (
              <div className="app-empty compact" style={C.empty}>
                <Icon name="book-open" size={18} />
                <p style={{ margin: 0 }}>{t('还没有生成译文', 'No translation yet')}</p>
                <small style={C.small}>{t('选择服务后点击「开始翻译」，进度会显示在这里。', 'Pick the service and press Start; progress appears here.')}</small>
              </div>
            )}
          </Card>

          <Card>
            <CardHead
              title={t('版式样张', 'Layout sample')}
              sub={t(
                '来自真实摘要的一段文字，译文由演示引擎生成；样张固定为简体中文。',
                'A passage from a real abstract translated by the demo engine; the sample is always Simplified Chinese.',
              )}
              right={<span className="app-pill">{layoutLabel}</span>}
            />

            <div
              className={`app-sample ${full.layout === 'alternate' ? 'alternate' : 'side'}`}
              style={{ ...C.sample, gridTemplateColumns: full.layout === 'alternate' ? '1fr' : '1fr 1fr' }}
            >
              <div className="app-sample-pane" style={C.samplePane}>
                <span className="app-sample-label" style={C.sampleLabel}>
                  {t('原文', 'Original')} · p.1 / {pageCount}
                </span>
                <p style={C.sampleText}>{SAMPLE_TEXT}</p>
              </div>
              <div className="app-sample-pane translated" style={{ ...C.samplePane, ...C.samplePaneTranslated }}>
                <span className="app-sample-label" style={C.sampleLabel}>
                  {t('译文', 'Translation')} · {sampleTargetLabel}
                </span>
                <p style={C.sampleText}>{demoTranslate(SAMPLE_TEXT)}</p>
              </div>
            </div>

            <div className="app-sample-foot" style={C.sampleFoot}>
              <Icon name="columns" size={10} />
              <span style={{ flex: 1, minWidth: 0 }}>
                {t(
                  '有鸭译会按段落对齐原文与译文；演示只展示一段摘要。',
                  'YouyaYi aligns paragraphs between source and translation; the demo shows one abstract passage.',
                )}
              </span>
              <span className="app-pill small" style={{ height: 21, fontSize: 11.1 }}>
                {full.layout === 'alternate' ? t('逐页交替', 'Page by page') : t('同页对照', 'Same page')}
              </span>
            </div>
          </Card>
        </div>
      </div>
    </div>
  )
}
