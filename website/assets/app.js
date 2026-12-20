(() => {
  const reducedMotion = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false;
  const easeApple = (t) => 1 - Math.pow(1 - t, 3);

  /* 1. Release manifest + SHA-256 copy */
  const versionEl = document.getElementById("version");
  const sizeEl = document.getElementById("size");
  const shaBtn = document.getElementById("sha-copy");
  const downloadHero = document.getElementById("download-hero");
  const downloadNav = document.getElementById("download-nav");

  const formatBytes = (bytes) => {
    if (!bytes) return "~38.7 МБ";
    const mb = bytes / (1024 * 1024);
    return `~${mb >= 100 ? Math.round(mb) : mb.toFixed(1).replace(".0", "")} МБ`;
  };

  fetch("/update.json", { cache: "no-store", headers: { Accept: "application/json" } })
    .then((r) => (r.ok ? r.json() : null))
    .then((manifest) => {
      if (!manifest?.version_name) return;
      if (versionEl) versionEl.textContent = `v${manifest.version_name}`;
      if (sizeEl && manifest.size_bytes) sizeEl.textContent = formatBytes(manifest.size_bytes);
      if (manifest.apk_url) {
        if (downloadHero) downloadHero.href = manifest.apk_url;
        if (downloadNav) downloadNav.href = manifest.apk_url;
      }
      if (shaBtn && manifest.sha256) {
        shaBtn.dataset.full = manifest.sha256;
        shaBtn.title = `Скопировать SHA-256: ${manifest.sha256}`;
      }
    })
    .catch(() => {});

  shaBtn?.addEventListener("click", async () => {
    const value = shaBtn.dataset.full;
    if (!value) {
      shaBtn.textContent = "SHA-256 в update.json";
      setTimeout(() => { shaBtn.textContent = "SHA-256"; }, 1800);
      return;
    }
    try {
      await navigator.clipboard.writeText(value);
      shaBtn.classList.add("is-copied");
      shaBtn.textContent = `${value.slice(0, 10)}… скопирован`;
      setTimeout(() => {
        shaBtn.classList.remove("is-copied");
        shaBtn.textContent = "SHA-256";
      }, 2000);
    } catch {
      shaBtn.textContent = `${value.slice(0, 12)}…`;
      setTimeout(() => { shaBtn.textContent = "SHA-256"; }, 2200);
    }
  });

  const linuxVersionEl = document.getElementById("linux-version");
  const linuxSizeEl = document.getElementById("linux-size");
  const linuxShaBtn = document.getElementById("linux-sha-copy");
  const downloadLinux = document.getElementById("download-linux");

  fetch("/desktop-update.json", { cache: "no-store", headers: { Accept: "application/json" } })
    .then((r) => (r.ok ? r.json() : null))
    .then((manifest) => {
      if (!manifest?.version_name) return;
      if (linuxVersionEl) linuxVersionEl.textContent = `v${manifest.version_name}`;
      if (linuxSizeEl && manifest.size_bytes) linuxSizeEl.textContent = formatBytes(manifest.size_bytes);
      if (downloadLinux && manifest.download_url) downloadLinux.href = manifest.download_url;
      if (linuxShaBtn && manifest.sha256) {
        linuxShaBtn.dataset.full = manifest.sha256;
        linuxShaBtn.title = `Скопировать SHA-256 Linux: ${manifest.sha256}`;
      }
    })
    .catch(() => {});

  linuxShaBtn?.addEventListener("click", async () => {
    const value = linuxShaBtn.dataset.full;
    if (!value) {
      linuxShaBtn.textContent = "SHA-256 в desktop-update.json";
      setTimeout(() => { linuxShaBtn.textContent = "SHA-256"; }, 1800);
      return;
    }
    try {
      await navigator.clipboard.writeText(value);
      linuxShaBtn.classList.add("is-copied");
      linuxShaBtn.textContent = `${value.slice(0, 10)}… скопирован`;
      setTimeout(() => {
        linuxShaBtn.classList.remove("is-copied");
        linuxShaBtn.textContent = "SHA-256";
      }, 2000);
    } catch {
      linuxShaBtn.textContent = `${value.slice(0, 12)}…`;
      setTimeout(() => { linuxShaBtn.textContent = "SHA-256"; }, 2200);
    }
  });

  /* 2. Scroll storytelling reveals */
  const reveals = document.querySelectorAll(".reveal");
  if (!reducedMotion && "IntersectionObserver" in window) {
    document.documentElement.classList.add("js-reveal");
    const io = new IntersectionObserver(
      (entries) => {
        entries.forEach((entry) => {
          if (!entry.isIntersecting) return;
          entry.target.classList.add("is-visible");
          io.unobserve(entry.target);
        });
      },
      { threshold: 0.08, rootMargin: "0px 0px -16px 0px" }
    );
    reveals.forEach((el) => {
      const rect = el.getBoundingClientRect();
      if (rect.top < window.innerHeight * 0.96) el.classList.add("is-visible");
      else io.observe(el);
    });
  } else {
    reveals.forEach((el) => el.classList.add("is-visible"));
  }

  /* 3. Interactive phone chat demo */
  const thread = document.getElementById("chat-thread");
  const peerStatus = document.getElementById("peer-status");
  const btnSend = document.getElementById("demo-send");
  const btnComposerSend = document.getElementById("composer-send");
  const btnHop = document.getElementById("demo-hop");
  let viaNodeB = false;
  let sampleIdx = 0;

  const samples = [
    { text: "Я у северного выхода, связь по BLE держится.", hop: "через B", reply: "Принял, уже подхожу." },
    { text: "Фото схемы отправил. Без интернета дошло.", hop: "через B", reply: "Открылось чётко." },
    { text: "Проверяю маршрут — пакет подписан Ed25519.", hop: "через B", reply: "ACK вернулся за секунду." },
  ];

  const tickSvg = () =>
    `<span class="tick-slot" aria-hidden="true">` +
    `<svg class="st-clock" viewBox="0 0 14 14" fill="none"><circle cx="7" cy="7" r="5" stroke="currentColor" stroke-width="1.3"/><path d="M7 4.2V7l1.8 1.2" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/></svg>` +
    `<svg class="st-one" viewBox="0 0 16 12" fill="none"><path d="M2 6.5l3.2 3.2L11.5 3" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/></svg>` +
    `<svg class="st-two" viewBox="0 0 18 12" fill="none"><path d="M1.5 6.5l3.1 3.2L10.6 3M6.2 9.7L12.6 3" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/></svg>` +
    `</span>`;

  const nowTime = () => {
    const d = new Date();
    return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
  };

  const revealBubble = (el, delay = 0) => {
    if (reducedMotion) { el.classList.add("is-in"); return; }
    setTimeout(() => {
      requestAnimationFrame(() => el.classList.add("is-in"));
    }, delay);
  };

  const animateTicks = (bubble, relay) => {
    if (reducedMotion) { bubble.dataset.status = "delivered"; return; }
    setTimeout(() => { bubble.dataset.status = "sent"; }, relay ? 620 : 420);
    setTimeout(() => { bubble.dataset.status = "delivered"; }, relay ? 1580 : 980);
  };

  const trimThread = () => {
    if (!thread) return;
    const msgs = thread.querySelectorAll(".msg");
    if (msgs.length > 6) msgs[0].remove();
    thread.scrollTop = thread.scrollHeight;
  };

  const updatePeerStatus = () => {
    if (!peerStatus) return;
    peerStatus.textContent = viaNodeB
      ? "Noise_XX · через узел B (2 прыжка)"
      : "Noise_XX · напрямую (1 прыжок)";
    peerStatus.classList.toggle("is-relay", viaNodeB);
    btnHop?.classList.toggle("is-active", viaNodeB);
    btnHop?.setAttribute("aria-pressed", String(viaNodeB));
  };

  const sendDemoMessage = () => {
    if (!thread) return;
    const item = samples[sampleIdx % samples.length];
    sampleIdx += 1;

    const out = document.createElement("div");
    out.className = "msg msg-out";
    out.dataset.status = "queued";
    out.innerHTML =
      `<div>${item.text}</div>` +
      `<div class="msg-meta">${viaNodeB ? `<span class="msg-hop">${item.hop}</span>` : ""}<span>${nowTime()}</span>${tickSvg()}</div>`;
    thread.appendChild(out);
    trimThread();
    revealBubble(out, 20);
    animateTicks(out, viaNodeB);

    setTimeout(() => {
      const reply = document.createElement("div");
      reply.className = "msg msg-in";
      reply.innerHTML = `<div>${item.reply}</div><div class="msg-meta"><span>${nowTime()}</span></div>`;
      thread.appendChild(reply);
      trimThread();
      revealBubble(reply, 20);
    }, viaNodeB ? 2050 : 1450);
  };

  btnHop?.addEventListener("click", () => {
    viaNodeB = !viaNodeB;
    updatePeerStatus();
  });
  btnSend?.addEventListener("click", sendDemoMessage);
  btnComposerSend?.addEventListener("click", sendDemoMessage);

  // Initial phone scene entrance
  if (thread) {
    const initial = thread.querySelectorAll(".msg");
    initial.forEach((el, i) => {
      revealBubble(el, 180 + i * 260);
      if (el.dataset.status === "queued") {
        setTimeout(() => animateTicks(el, false), 180 + i * 260 + 200);
      }
    });
  }

  /* 4. Interactive Store-Carry-Forward Mesh A -> B -> C */
  const meshSection = document.getElementById("mesh-stage");
  const curveAB = document.getElementById("curve-ab");
  const curveBC = document.getElementById("curve-bc");
  const packet = document.getElementById("mesh-packet");
  const nodeA = document.getElementById("node-a");
  const nodeB = document.getElementById("node-b");
  const nodeC = document.getElementById("node-c");
  const statusText = document.getElementById("mesh-status-text");
  const ttlBadge = document.getElementById("mesh-ttl");
  const meshBtns = document.querySelectorAll(".mesh-btn");

  let rafId = 0;
  let timerId = 0;

  const stopMesh = () => {
    cancelAnimationFrame(rafId);
    clearTimeout(timerId);
  };

  const setActiveBtn = (step) => {
    meshBtns.forEach((b) => b.classList.toggle("is-active", b.dataset.step === step));
  };

  const placePacketAt = (path, ratio) => {
    if (!path || !packet) return;
    const len = path.getTotalLength();
    const pt = path.getPointAtLength(len * ratio);
    packet.setAttribute("transform", `translate(${pt.x.toFixed(1)}, ${pt.y.toFixed(1)})`);
    packet.classList.add("is-visible");
  };

  const animateAlong = (path, duration, onDone) => {
    if (reducedMotion) { placePacketAt(path, 1); onDone?.(); return; }
    const start = performance.now();
    const tick = (now) => {
      const t = Math.min(1, (now - start) / duration);
      placePacketAt(path, easeApple(t));
      if (t < 1) rafId = requestAnimationFrame(tick);
      else onDone?.();
    };
    rafId = requestAnimationFrame(tick);
  };

  const setNodes = (state) => {
    [nodeA, nodeB, nodeC].forEach((n) => n?.classList.remove("is-active", "is-done", "is-pulsing"));
    curveAB?.classList.remove("is-drawn");
    curveBC?.classList.remove("is-drawn");
    if (state === "ab") {
      nodeA?.classList.add("is-active");
      curveAB?.classList.add("is-drawn");
      statusText.textContent = "A передаёт зашифрованный пакет соседу B";
      ttlBadge.textContent = "TTL 7 → 6";
      setActiveBtn("ab");
    } else if (state === "store") {
      nodeA?.classList.add("is-done");
      nodeB?.classList.add("is-active", "is-pulsing");
      curveAB?.classList.add("is-drawn");
      statusText.textContent = "B хранит пакет в буфере · ждёт встречи с C";
      ttlBadge.textContent = "до 48 ч";
      setActiveBtn("store");
    } else if (state === "bc") {
      nodeA?.classList.add("is-done");
      nodeB?.classList.add("is-done");
      nodeC?.classList.add("is-active");
      curveAB?.classList.add("is-drawn");
      curveBC?.classList.add("is-drawn");
      statusText.textContent = "C получает пакет и возвращает ACK";
      ttlBadge.textContent = "TTL 6 → 5";
      setActiveBtn("bc");
    }
  };

  const runMeshSequence = () => {
    stopMesh();
    setNodes("ab");
    animateAlong(curveAB, 950, () => {
      setNodes("store");
      timerId = setTimeout(() => {
        setNodes("bc");
        animateAlong(curveBC, 950, () => {
          nodeC?.classList.add("is-done", "is-pulsing");
          statusText.textContent = "Доставлено без интернета · ACK подтверждён";
          ttlBadge.textContent = "2 прыжка";
          if (!reducedMotion) {
            timerId = setTimeout(() => runMeshSequence(), 2800);
          }
        });
      }, 1600);
    });
  };

  meshBtns.forEach((btn) => {
    btn.addEventListener("click", () => {
      stopMesh();
      const step = btn.dataset.step;
      if (step === "replay") return runMeshSequence();
      if (step === "ab") { setNodes("ab"); placePacketAt(curveAB, 0.5); }
      if (step === "store") { setNodes("store"); placePacketAt(curveAB, 1); }
      if (step === "bc") { setNodes("bc"); placePacketAt(curveBC, 1); }
    });
  });

  if (meshSection && curveAB && curveBC && packet) {
    if (reducedMotion || !("IntersectionObserver" in window)) {
      setNodes("store");
      placePacketAt(curveAB, 1);
    } else {
      const meshIo = new IntersectionObserver(
        (entries) => {
          if (!entries[0].isIntersecting) return;
          runMeshSequence();
          meshIo.disconnect();
        },
        { threshold: 0.25 }
      );
      meshIo.observe(meshSection);
    }
  }
})();
