import { AccordionItem, AccordionPanel, AccordionTrigger } from '@/components/ui/accordion'

interface FaqAccordionItemProps {
  value: string
  title: string
  description: string
}

export function FaqAccordionItem({ value, title, description }: FaqAccordionItemProps) {
  return (
    <AccordionItem value={value} render={<li />} className="row">
      <AccordionTrigger className="hd">{title}</AccordionTrigger>
      <AccordionPanel render={<section />} className="pn" aria-label={title} keepMounted>
        <p>{description}</p>
      </AccordionPanel>
    </AccordionItem>
  )
}
