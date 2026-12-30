<script lang="ts" module>
  import type { Plan } from './types';

  /**
   * 追加の計画を作った結果。入力の誤り(422)はフォームの中で出すので、ここには来ない。
   * ok が偽なのは、それ以外の失敗(CLI が無い・設定が読めないなど。確認の画面で出す)
   */
  export type AddPlanned = { ok: true; plan: Plan } | { ok: false; error: unknown };
</script>

<script lang="ts">
  import { onDestroy, tick } from 'svelte';
  import Icon from './Icon.svelte';
  import { AuthError, WriteError, createMarketPlan } from './api';
  import { fmtTime, t } from './i18n.svelte';
  import { errorView, isInputError, type Problem } from './problem';
  import { tx } from './text';
  import { HARNESS_NAME, type MarketHarness, type MarketPlanRequest, type MarketplaceAddForm } from './types';

  let {
    harness,
    forms,
    source = $bindable(''),
    gitRef = $bindable(''),
    onplanned,
    onauth,
  }: {
    harness: MarketHarness;
    /** このハーネスが受け付ける形(説明の文を変える。入力の検査はサーバーがする) */
    forms: MarketplaceAddForm[];
    source?: string;
    gitRef?: string;
    /** 計画ができた(または、確認の画面で出す失敗になった)。req は「確かめ直す」で送り直す */
    onplanned: (req: MarketPlanRequest, planned: AddPlanned) => void;
    onauth: () => void;
  } = $props();

  let inputEl: HTMLInputElement | undefined = $state();
  let refEl: HTMLInputElement | undefined = $state();
  let checking = $state(false);
  /** 入力の誤り。empty は画面の先読み(要求を送らない)、server はサーバーの 422 */
  let error = $state<{ kind: 'empty' } | { kind: 'server'; code: string; problem: Problem } | null>(null);
  /** パネルを閉じた後に届いた応答は捨てる */
  let alive = true;
  onDestroy(() => (alive = false));

  const view = $derived(error?.kind === 'server' ? errorView(error.code, error.problem, t, tx, fmtTime) : null);
  /** ブランチ・タグの欄の誤り(それ以外は取得元の欄に出す) */
  const onRef = $derived(error?.kind === 'server' && error.code === 'market_ref_invalid');
  const help = $derived(t(forms.includes('jsonFile') ? 'mkt.add.helpClaude' : 'mkt.add.helpOther'));

  async function submit(e: SubmitEvent) {
    e.preventDefault();
    if (checking) return;
    const s = source.trim();
    if (!s) {
      error = { kind: 'empty' };
      inputEl?.focus();
      return;
    }
    const ref = gitRef.trim();
    const req: MarketPlanRequest = { harness, action: 'add', source: s, ...(ref ? { gitRef: ref } : {}) };
    checking = true;
    error = null;
    try {
      const plan = await createMarketPlan(req);
      if (alive) onplanned(req, { ok: true, plan });
    } catch (err) {
      if (!alive) return;
      if (err instanceof AuthError) return onauth();
      if (err instanceof WriteError && isInputError(err.code)) {
        // 確認の画面は開かず、誤りのある欄の下に出して、焦点はその欄に置く
        error = { kind: 'server', code: err.code, problem: err.problem };
        await tick();
        (err.code === 'market_ref_invalid' ? refEl : inputEl)?.focus();
      } else onplanned(req, { ok: false, error: err });
    } finally {
      checking = false;
    }
  }
</script>

{#snippet message()}
  <p class="err">
    <Icon name="alert" size={13} /><span
      >{#if view}{view.head}{#each view.detail as d, i (i)}<span class="more">{d}</span>{/each}{:else}{t('mkt.add.empty')}{/if}</span
    >
  </p>
{/snippet}

<form class="add" id="mkt-add-{harness}" aria-labelledby="mkt-add-title-{harness}" onsubmit={submit} novalidate>
  <p class="legend" id="mkt-add-title-{harness}">{t('mkt.add.legend', { harness: HARNESS_NAME[harness] })}</p>
  <div class="field">
    <label for="mkt-src-{harness}">{t('mkt.add.source')}</label>
    <input
      id="mkt-src-{harness}"
      type="text"
      bind:this={inputEl}
      bind:value={source}
      oninput={() => (error = null)}
      autocomplete="off"
      autocapitalize="off"
      spellcheck="false"
      translate="no"
      maxlength="1024"
      aria-invalid={error && !onRef ? true : undefined}
      aria-describedby="mkt-err-{harness} mkt-help-{harness}"
    />
    <!-- 誤りの文が後から入っても読み上げるよう、枠は先に置く -->
    <div role="alert" id="mkt-err-{harness}">
      {#if error && !onRef}{@render message()}{/if}
    </div>
    <p class="help" id="mkt-help-{harness}">{help}</p>
  </div>
  <div class="field ref">
    <label for="mkt-ref-{harness}">{t('mkt.add.ref')}</label>
    <input
      id="mkt-ref-{harness}"
      type="text"
      bind:this={refEl}
      bind:value={gitRef}
      oninput={() => (error = null)}
      autocomplete="off"
      autocapitalize="off"
      spellcheck="false"
      translate="no"
      maxlength="100"
      aria-invalid={onRef ? true : undefined}
      aria-describedby="mkt-ref-err-{harness}"
    />
    <div role="alert" id="mkt-ref-err-{harness}">
      {#if onRef}{@render message()}{/if}
    </div>
  </div>
  <button type="submit" class="plain" aria-disabled={checking} aria-busy={checking}>
    {checking ? t('mkt.add.checking') : t('mkt.add.review')}
  </button>
  <p class="foot">{t('mkt.add.foot', { harness: HARNESS_NAME[harness] })}</p>
</form>

<style>
  .add {
    margin-top: 8px;
    padding: 10px 12px 12px;
    border: 1px solid var(--line);
    border-radius: 6px;
  }
  .legend {
    font-weight: 600;
    padding-bottom: 4px;
    border-bottom: 1px solid var(--hair);
  }
  .field {
    margin-top: 8px;
  }
  label {
    display: block;
    font-size: var(--fs-1);
    font-weight: 600;
    margin-bottom: 2px;
  }
  input {
    width: 100%;
    min-width: 0;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: var(--surface);
    padding: 4px 8px;
    font-family: var(--mono);
    font-size: var(--fs-1);
  }
  .ref input {
    max-width: 260px;
  }
  input[aria-invalid='true'] {
    border: 2px dashed var(--warn);
  }
  .help,
  .foot {
    margin-top: 3px;
    font-size: var(--fs-1);
    color: var(--ink-2);
    max-width: 65ch;
  }
  .foot {
    margin-top: 6px;
  }
  .err {
    display: flex;
    gap: 6px;
    align-items: flex-start;
    margin-top: 4px;
    color: var(--warn);
    font-size: var(--fs-1);
    font-weight: 600;
  }
  .err :global(svg) {
    flex: none;
    margin-top: 2px;
  }
  .err > span {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .more {
    display: block;
    font-weight: 400;
    color: var(--ink);
  }
  .plain {
    margin-top: 10px;
    border: 1px solid var(--line);
    background: var(--surface);
    padding: 5px 14px;
    font-weight: 600;
    border-radius: 6px;
  }
  .plain:hover:not([aria-disabled='true']) {
    background: var(--hover);
  }
  .plain[aria-disabled='true'] {
    cursor: progress;
    color: var(--ink-2);
  }
</style>
