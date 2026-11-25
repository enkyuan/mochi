<script lang="ts">
  const loose: Record<string, unknown> = { 'xml:lang': 'en', 'aria-hidden': 'yes', hidden: 'until-found', foo: 'bar' }
  const checked: Record<string, unknown> = { type: 'checkbox', checked: 'checked' }
</script>

<div {...loose}>x</div>
<input {...checked} />
