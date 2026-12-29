<script lang="ts">
  import Icon from '../enter/Icon.svelte';
  import { t } from '../lib/i18n';
  import picture from './pictures/envelope.webp';

  // What Envelope is, for whoever comes to its address without an account. It lies below what one signs in with, and its
  // first line can already be seen there.
  const points = [
    { icon: 'layers', title: t('cloud.about.accounts'), text: t('cloud.about.accountsText') },
    { icon: 'server', title: t('cloud.about.server'), text: t('cloud.about.serverText') },
    { icon: 'spark', title: t('cloud.about.agents'), text: t('cloud.about.agentsText') },
    { icon: 'code', title: t('cloud.about.open'), text: t('cloud.about.openText'), link: 'https://github.com/burakgon/envelope' },
  ] as const;
</script>

<section class="e-about" aria-labelledby="about">
  <h2 id="about">{t('cloud.about.title')}</h2>
  <!-- Comes after everything else: nobody waits for it to sign in. -->
  <img src={picture} width="1440" height="900" alt={t('cloud.about.picture')} loading="lazy" decoding="async" fetchpriority="low" />
  <ul>
    {#each points as p (p.title)}
      <li>
        <Icon name={p.icon} size={18} />
        <h3>{p.title}</h3>
        <p>
          {p.text}
          {#if 'link' in p}<a href={p.link} target="_blank" rel="noopener noreferrer">{t('cloud.about.source')}</a>{/if}
        </p>
      </li>
    {/each}
  </ul>
  <p class="e-hint">{t('cloud.about.data')}</p>
</section>

<style>
  .e-about {
    width: min(1120px, 100%);
    margin: 0 auto;
    padding: 0 28px;
  }
  h2 {
    max-width: 640px;
    margin: 0 auto 44px;
    font-size: 24px;
    line-height: 32px;
    font-weight: 620;
    letter-spacing: -.02em;
    text-align: center;
    text-wrap: balance;
    color: var(--strong);
  }
  img {
    display: block;
    width: 100%;
    height: auto;
    border-radius: 16px;
    background: #151515;
    box-shadow: 0 0 0 1px rgb(255 255 255 / .09), 0 30px 90px rgb(0 0 0 / .5);
  }
  ul {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 34px 56px;
    margin: 60px 0 0;
  }
  li {
    display: grid;
    grid-template-columns: 18px 1fr;
    align-content: start;
    gap: 4px 16px;
  }
  li > :global(svg) {
    margin-top: 2px;
    color: var(--t2);
  }
  h3 {
    font-size: 15px;
    line-height: 22px;
    font-weight: 600;
    color: var(--t1);
  }
  li p {
    grid-column: 2;
    color: var(--t2);
    line-height: 21px;
    text-wrap: pretty;
  }
  a {
    color: var(--t1);
    text-decoration: underline;
    text-decoration-color: rgb(255 255 255 / .35);
    text-underline-offset: 3px;
  }
  a:hover {
    text-decoration-color: currentColor;
  }
  .e-hint {
    max-width: 640px;
    margin: 48px auto 0;
    text-align: center;
  }
  @media (max-width: 640px) {
    .e-about {
      padding: 0 20px;
    }
    h2 {
      margin-bottom: 30px;
      font-size: 21px;
      line-height: 28px;
    }
    ul {
      grid-template-columns: 1fr;
      gap: 26px;
      margin-top: 40px;
    }
    /* All of it would be too small to see anything: the places and the list. */
    img {
      aspect-ratio: 5 / 6;
      object-fit: cover;
      object-position: left top;
    }
  }
</style>
