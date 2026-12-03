(() => {
  const version = document.getElementById("version");
  const size = document.getElementById("size");
  const sha = document.getElementById("sha");
  const copy = document.getElementById("sha-copy");
  const downloadVersion = document.getElementById("download-version");
  const downloadSize = document.getElementById("download-size");
  const downloadSha = document.getElementById("download-sha");
  const downloadLink = document.getElementById("download-hero");

  const formatBytes = (bytes) => {
    if (!bytes) return "—";
    const mb = bytes / (1024 * 1024);
    return `${mb >= 100 ? Math.round(mb) : mb.toFixed(1).replace(".0", "")} МБ`;
  };

  const apply = (manifest) => {
    if (!manifest || !manifest.version_name) return;
    version.textContent = manifest.version_name;
    if (downloadVersion) downloadVersion.textContent = manifest.version_name;
    size.textContent = formatBytes(manifest.size_bytes);
    if (downloadSize) downloadSize.textContent = formatBytes(manifest.size_bytes);
    if (sha && manifest.sha256) sha.textContent = `${manifest.sha256.slice(0, 16)}…`;
    if (downloadSha && manifest.sha256) downloadSha.textContent = manifest.sha256;
    if (downloadLink) downloadLink.href = manifest.apk_url || "/download/relay-latest.apk";
    copy.dataset.full = manifest.sha256 || "";
    copy.setAttribute("aria-label", "Скопировать SHA-256 APK");
  };

  copy.addEventListener("click", async () => {
    const value = copy.dataset.full;
    if (!value) return;
    try {
      await navigator.clipboard.writeText(value);
      copy.textContent = "SHA-256 скопирован";
      setTimeout(() => { sha.textContent = `${value.slice(0, 16)}…`; }, 1800);
    } catch { /* clipboard unavailable */ }
  });

  fetch("/update.json", { cache: "no-store", headers: { Accept: "application/json" } })
    .then((response) => response.ok ? response.json() : null)
    .then(apply)
    .catch(() => {});
})();
