<script lang="ts">
  import { Dialog } from 'bits-ui';
  import { m } from '../paraglide/messages.js';
  import { focusPage } from '../lib/focus';

  let {
    open = $bindable(false),
    kind,
    onsave,
  }: {
    open?: boolean;
    /// `newer`: the file came from a newer Otofu, shown once on open with an
    /// OK. `older`: saving would write a format older builds cannot open, so
    /// the user is asked first; `onsave` is called only on Save.
    kind: 'newer' | 'older';
    onsave: () => void;
  } = $props();

  function save() {
    open = false;
    onsave();
  }
</script>

<Dialog.Root bind:open>
  <Dialog.Portal>
    <Dialog.Overlay class="scrim" />
    <Dialog.Content class="sheet-dialog" onCloseAutoFocus={focusPage}>
      <div class="notice">
        <div class="heading">
          <Dialog.Title class="title">
            {kind === 'newer' ? m.version_newer_title() : m.version_older_title()}
          </Dialog.Title>
          <Dialog.Description class="description">
            {kind === 'newer' ? m.version_newer_body() : m.version_older_body()}
          </Dialog.Description>
        </div>

        <div class="actions">
          {#if kind === 'newer'}
            <Dialog.Close type="button" class="button primary">{m.version_ok()}</Dialog.Close>
          {:else}
            <Dialog.Close type="button" class="button quiet">{m.version_cancel()}</Dialog.Close>
            <button type="button" class="button primary" onclick={save}>{m.version_save()}</button>
          {/if}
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
