import { PersonCard } from '@/components/models-x/person-card'

export function Team() {
  return (
    <section>
      <PersonCard href="/ana" title="Ana" src="/ana.png" description="CEO" />
      <PersonCard href="/bo" title="Bo" src="/bo.png" description="CTO" />
      <PersonCard href="/cy" title="Cy" src="/cy.png" description="COO" />
    </section>
  )
}
