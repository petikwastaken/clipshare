// Spuštěno jako Discord Activity? Discord načte kořen ("/") a přidá do adresy
// ?frame_id=…&instance_id=…&platform=… – v tom případě místo landing page
// otevřeme stránku pro Activity (parametry předáme dál, SDK je potřebuje).
//
// Pozor: přesměrování změní document.referrer z Discordu (https://discord.com)
// na naši stránku. Embedded App SDK podle referreru určuje, komu posílá
// handshake – se špatným originem by zpráva zahodila a Discord by nikdy
// neodpověděl. Proto původní origin předáme v parametru cs_ref
// a activity-referrer.js ho na activity.html vrátí.
(function () {
  var p = new URLSearchParams(location.search);
  if (!p.has("frame_id") || !p.has("instance_id")) return;
  try {
    if (document.referrer) p.set("cs_ref", new URL(document.referrer).origin);
  } catch (e) { /* bez referreru → SDK použije "*" */ }
  location.replace("/activity.html?" + p.toString());
})();
