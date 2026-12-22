const iconModules = import.meta.glob('../../assets/icons/*.svg', {
  query: '?raw',
  import: 'default',
  eager: true,
})

export default function AppIcon({ name, size = 12, className = '' }) {
  const raw = iconModules[`../../assets/icons/${name}.svg`]

  if (!raw) {
    return null
  }

  return (
    <span
      className={`app-icon ${className}`}
      style={{ width: size, height: size }}
      aria-hidden="true"
      dangerouslySetInnerHTML={{ __html: raw }}
    />
  )
}
