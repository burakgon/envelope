<script lang="ts">
  import { t } from '../lib/i18n';
  import { Bot, Code, ExternalLink, Layers, Server } from '../lib/icons';
  import dark from './pictures/inbox-dark.webp';
  import light from './pictures/inbox-light.webp';

  // What Envelope is, for who comes to its address without an account. Beside the card to sign in, on
  // narrow screens below it.
  const picture = document.documentElement.dataset.theme === 'dark' ? dark : light;
  const points = [
    { icon: Layers, title: t('cloud.about.accounts'), text: t('cloud.about.accountsText') },
    { icon: Server, title: t('cloud.about.server'), text: t('cloud.about.serverText') },
    { icon: Bot, title: t('cloud.about.agents'), text: t('cloud.about.agentsText') },
    { icon: Code, title: t('cloud.about.open'), text: t('cloud.about.openText'), link: 'https://github.com/burakgon/envelope' },
  ];
</script>

<section class="about" aria-labelledby="about">
  <h2 id="about">{t('cloud.about.title')}</h2>
  <!-- Comes after everything else: nobody waits for it to sign in. -->
  <img src={picture} width="1280" height="800" alt={t('cloud.about.picture')} loading="lazy" decoding="async" fetchpriority="low" />
  <ul>
    {#each points as { icon: Icon, title, text, link } (title)}
      <li>
        <Icon size={17} />
        <h3>{title}</h3>
        <p>
          {text}
          {#if link}<a href={link} target="_blank" rel="noopener noreferrer">{t('cloud.about.source')} <ExternalLink size={12} /></a>{/if}
        </p>
      </li>
    {/each}
  </ul>
  <p class="data">{t('cloud.about.data')}</p>
</section>

<style>
  .about {
    width: min(620px, 100%);
    min-width: 0;
  }
  h2 {
    margin: 0 0 20px;
    font-size: var(--text-xl);
    font-weight: 600;
    line-height: 1.35;
    letter-spacing: -0.01em;
    text-wrap: balance;
  }
  img {
    display: block;
    width: 100%;
    height: auto;
    border-radius: var(--r-lg);
    background: var(--bg-elevated);
    box-shadow: 0 0 0 1px var(--border-strong), var(--shadow-md, var(--shadow-lg));
  }
  ul {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 18px 32px;
    margin: 26px 0 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: grid;
    grid-template-columns: 17px 1fr;
    align-content: start;
    gap: 3px 11px;
  }
  li > :global(svg) {
    margin-top: 1px;
    color: var(--accent-text);
  }
  h3 {
    margin: 0;
    font-size: var(--text-base);
    font-weight: 600;
  }
  li p {
    grid-column: 2;
    margin: 0;
    color: var(--text-2);
    line-height: 1.5;
  }
  a {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    color: var(--accent-text);
    text-decoration: none;
  }
  a:hover {
    text-decoration: underline;
  }
  .data {
    margin: 22px 0 0;
    padding-top: 14px;
    border-top: 1px solid var(--border);
    color: var(--text-3);
    font-size: var(--text-sm);
    line-height: 1.5;
  }
  @media (max-width: 560px) {
    ul {
      grid-template-columns: 1fr;
    }
    /* All of it would be too small to see anything: the folders and the list. */
    img {
      aspect-ratio: 5 / 6;
      object-fit: cover;
      object-position: left top;
    }
  }
</style>
