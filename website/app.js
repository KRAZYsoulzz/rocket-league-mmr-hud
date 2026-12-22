(function () {
  'use strict';

  const REPO = 'KRAZYsoulzz/rocket-league-mmr-hud';
  const LATEST_FALLBACK = `https://github.com/${REPO}/releases/latest`;

  // Update lobby share URL to live hostname
  const shareEl = document.getElementById('share-url');
  if (shareEl && location.hostname && location.hostname !== 'localhost' && location.hostname !== '127.0.0.1') {
    shareEl.textContent = location.hostname;
  }

  // Toast & copy helper
  const toast = document.getElementById('toast');
  let toastTimer = null;
  function showToast(msg) {
    if (!toast) return;
    toast.textContent = msg;
    toast.classList.add('show');
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => toast.classList.remove('show'), 2200);
  }

  document.querySelectorAll('[data-copy-target]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      const el = document.getElementById(btn.dataset.copyTarget);
      if (!el) return;
      const val = el.textContent.trim();
      try { await navigator.clipboard.writeText(val); } catch {
        const ta = document.createElement('textarea');
        ta.value = val; document.body.appendChild(ta); ta.select(); document.execCommand('copy'); ta.remove();
      }
      showToast(`Copied ${btn.dataset.label || 'link'}: ${val}`);
    });
  });

  // Live GitHub release sync
  async function syncRelease() {
    try {
      const r = await fetch(`https://api.github.com/repos/${REPO}/releases/latest`);
      if (r.ok) {
        const rel = await r.json();
        const exe = (rel.assets || []).find((a) => a.name.endsWith('.exe'));
        const ver = rel.tag_name || 'v0.1.13';
        const mb = exe ? `${(exe.size / 1048576).toFixed(1)} MB` : '22.6 MB';
        const url = exe ? exe.browser_download_url : LATEST_FALLBACK;
        document.querySelectorAll('.js-dl-link').forEach((a) => a.setAttribute('href', url));
        const hv = document.getElementById('hero-ver');
        if (hv) hv.textContent = `${ver} LIVE`;
        const dm = document.getElementById('dl-meta');
        if (dm) dm.textContent = `${ver} • ${mb} • Auto-Updates`;
        const cm = document.getElementById('cta-meta');
        if (cm) cm.textContent = `${ver} • ${mb} • Free & Open Source`;
      }
    } catch { /* fallback stays */ }

    try {
      const r = await fetch(`https://api.github.com/repos/${REPO}/releases?per_page=100`);
      if (r.ok) {
        const rels = await r.json();
        let total = 0;
        for (const rel of rels) {
          for (const a of rel.assets || []) {
            if (a.name.endsWith('.exe')) total += a.download_count || 0;
          }
        }
        if (total > 0) {
          const hd = document.getElementById('hero-dl-count');
          if (hd) hd.textContent = `${total} DOWNLOADS`;
          const sd = document.getElementById('stat-dls');
          if (sd) sd.textContent = String(total);
        }
      }
    } catch { /* default stays */ }
  }
  syncRelease();

  // Subtle Orange/Blue Arena Sparks
  const canvas = document.getElementById('arena-sparks');
  if (canvas && !matchMedia('(prefers-reduced-motion: reduce)').matches) {
    const ctx = canvas.getContext('2d');
    const sparks = Array.from({ length: 36 }, (_, i) => ({
      x: Math.random(),
      y: Math.random(),
      r: 0.9 + Math.random() * 1.8,
      vy: 0.00022 + Math.random() * 0.00045,
      vx: (Math.random() - 0.5) * 0.0002,
      col: i % 2 === 0 ? '56, 189, 248' : '249, 115, 22',
      a: 0.2 + Math.random() * 0.42,
    }));
    const resize = () => { canvas.width = innerWidth; canvas.height = innerHeight; };
    resize();
    window.addEventListener('resize', resize, { passive: true });
    const draw = () => {
      ctx.clearRect(0, 0, canvas.width, canvas.height);
      for (const s of sparks) {
        s.y -= s.vy; s.x += s.vx;
        if (s.y < -0.02) { s.y = 1.02; s.x = Math.random(); }
        ctx.fillStyle = `rgba(${s.col}, ${s.a})`;
        ctx.beginPath(); ctx.arc(s.x * canvas.width, s.y * canvas.height, s.r, 0, Math.PI * 2); ctx.fill();
      }
      requestAnimationFrame(draw);
    };
    requestAnimationFrame(draw);
  }

  // Hero subtle tilt
  const heroTilt = document.getElementById('hero-tilt');
  const heroCard = heroTilt?.querySelector('.real-wings-card');
  if (heroTilt && heroCard && !matchMedia('(prefers-reduced-motion: reduce)').matches) {
    heroTilt.addEventListener('pointermove', (e) => {
      const r = heroCard.getBoundingClientRect();
      const px = (e.clientX - r.left) / r.width - 0.5;
      const py = (e.clientY - r.top) / r.height - 0.5;
      heroCard.style.transform = `rotateX(${(-py * 5).toFixed(2)}deg) rotateY(${(px * 6).toFixed(2)}deg)`;
    });
    heroTilt.addEventListener('pointerleave', () => { heroCard.style.transform = 'none'; });
  }

  // Live Scoreboard Wings Sandbox
  const stage = document.getElementById('sb-stage');
  const sim = { w: 12, l: 3, net: 84, streak: 2, selfMmr: 1300, mateMmr: 1314 };

  function renderSession() {
    const games = sim.w + sim.l;
    const pct = games ? Math.round((sim.w / games) * 100) : 0;
    document.getElementById('sp-w').textContent = `${sim.w}W`;
    document.getElementById('sp-l').textContent = `${sim.l}L`;
    document.getElementById('sp-pct').textContent = `${pct}%`;
    const mmrEl = document.getElementById('sp-mmr');
    mmrEl.textContent = `${sim.net >= 0 ? '+' : ''}${sim.net}`;
    mmrEl.className = `mmr ${sim.net >= 0 ? 'pos' : 'neg'}`;
    const st = document.getElementById('sp-streak');
    st.textContent = sim.streak >= 0 ? `W${Math.max(0, sim.streak)}` : `L${Math.abs(sim.streak)}`;
    st.className = `sp-streak ${sim.streak < 0 ? 'cold' : ''}`;
    document.getElementById('mmr-self').textContent = String(sim.selfMmr);
    document.getElementById('mmr-mate').textContent = String(sim.mateMmr);
  }

  document.getElementById('btn-win')?.addEventListener('click', () => {
    sim.w += 1; sim.net += 9; sim.selfMmr += 9; sim.mateMmr += 9;
    sim.streak = sim.streak >= 0 ? sim.streak + 1 : 1;
    renderSession();
  });
  document.getElementById('btn-loss')?.addEventListener('click', () => {
    sim.l += 1; sim.net -= 9; sim.selfMmr -= 9; sim.mateMmr -= 9;
    sim.streak = sim.streak <= 0 ? sim.streak - 1 : -1;
    renderSession();
  });
  document.getElementById('btn-reset')?.addEventListener('click', () => {
    sim.w = 12; sim.l = 3; sim.net = 84; sim.streak = 2; sim.selfMmr = 1300; sim.mateMmr = 1314;
    renderSession();
  });

  document.querySelectorAll('#club-swatches .sw').forEach((btn) => {
    btn.addEventListener('click', () => {
      document.querySelectorAll('#club-swatches .sw').forEach((b) => b.classList.remove('active'));
      btn.classList.add('active');
      stage?.style.setProperty('--left-accent', btn.dataset.l);
      stage?.style.setProperty('--right-accent', btn.dataset.r);
    });
  });

  document.getElementById('sl-opacity')?.addEventListener('input', (e) => {
    const v = Number(e.target.value);
    document.getElementById('op-val').textContent = `${v}%`;
    stage?.style.setProperty('--wing-opacity', String(v / 100));
  });

  document.getElementById('tg-rank')?.addEventListener('change', (e) => {
    document.querySelectorAll('.rtag').forEach((el) => {
      el.classList.toggle('hidden', !e.target.checked);
    });
  });

  // Screenshot Gallery Tabs
  const galImg = document.getElementById('gal-img');
  const galCap = document.getElementById('gal-cap');
  document.querySelectorAll('.gtab').forEach((tab) => {
    tab.addEventListener('click', () => {
      document.querySelectorAll('.gtab').forEach((t) => t.classList.remove('active'));
      tab.classList.add('active');
      if (galImg) galImg.src = `./assets/${tab.dataset.shot}`;
      if (galCap) galCap.textContent = tab.dataset.cap;
    });
  });
})();
