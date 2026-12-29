interface PersonCardProps {
  href: string
  title: string
  src: string
  description: string
}

export function PersonCard({ href, title, src, description }: PersonCardProps) {
  return (
    <a className="card" href={href}>
      <img alt={title} src={src} />
      <h3>{title}</h3>
      <p>{description}</p>
    </a>
  )
}
