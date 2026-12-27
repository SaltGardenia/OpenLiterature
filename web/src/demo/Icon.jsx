const iconModules = import.meta.glob('../../../assets/icons/*.svg', {
  query: '?raw',
  import: 'default',
  eager: true,
})

const ALIASES = {
  info: 'book-open',
  translate: 'globe',
  automation: 'clock',
  settings2: 'settings',
  panel: 'panel-right',
  brain: 'sparkles',
  quote: 'book-open',
  image: 'file',
}

export default function Icon({ name, size = 12, className = '', style }) {
  const resolved = ALIASES[name] || name
  const raw = iconModules[`../../../assets/icons/${resolved}.svg`]
  if (!raw) return null
  return (
    <span
      className={`app-icon ${className}`}
      style={{ width: size, height: size, ...style }}
      aria-hidden="true"
      dangerouslySetInnerHTML={{ __html: raw }}
    />
  )
}
