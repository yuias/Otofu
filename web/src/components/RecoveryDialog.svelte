<script lang="ts">
  import { Dialog } from 'bits-ui';
  import { m } from '../paraglide/messages.js';
  import { focusPage } from '../lib/focus';

  let {
    open = $bindable(false),
    name,
    onrestore,
    ondiscard,
    onlater,
  }: {
    open?: boolean;
    name: string;
    onrestore: () => void;
    ondiscard: () => void;
    /// The dialog was dismissed without choosing, so the copy is kept for the
    /// next start.
    onlater: () => void;
  } = $props();

  // Closing from a button also reports a change of `open`, which must not
  // count as dismissing.
  let answered = false;

  $effect(() => {
    if (open) answered = false;
  });

  function answer(done: () => void) {
    answered = true;
    open = false;
    done();
  }
</script>

<Dialog.Root
  bind:open
  onOpenChange={(next) => {
    if (!next && !answered) onlater();
  }}
>
  <Dialog.Portal>
    <Dialog.Overlay class="scrim" />
    <Dialog.Content class="sheet-dialog" onCloseAutoFocus={focusPage}>
      <div class="notice">
        <div class="heading">
          <Dialog.Title class="title">{m.recover_title({ name })}</Dialog.Title>
          <Dialog.Description class="description">{m.recover_body()}</Dialog.Description>
        </div>

        <div class="actions">
          <button type="button" class="button quiet" onclick={() => answer(ondiscard)}>
            {m.recover_discard()}
          </button>
          <button type="button" class="button primary" onclick={() => answer(onrestore)}>
            {m.recover_restore()}
          </button>
        </div>
      </div>
    </Dialog.Content>
  </Dialog.Portal>
</Dialog.Root>

<style>
  /* .scrim, .sheet-dialog and the .actions/.button rules live in app.css,
     shared with every sheet dialog. */
  .notice {
    display: flex;
    flex-direction: column;
    gap: var(--space-6);
  }

  .heading {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
</style>
