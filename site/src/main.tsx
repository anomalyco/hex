import { hydrateRoot } from "react-dom/client"
import Root from "./Root"
import "./styles.css"

hydrateRoot(document.getElementById("root")!, <Root />)

// The nav kit's script marks up the navigation as it sets it up; load it after
// hydration so the HTML React hydrates is the HTML the server rendered.
const navigation = document.createElement("script")
navigation.src = `${import.meta.env.BASE_URL}brand/anomaly-nav/anomaly-nav.js`
document.head.append(navigation)
// The logo's menu (a right-click on the lockup copies the brand's files as SVG), after the kit's script.
const brandMenu = document.createElement("script")
brandMenu.src = `${import.meta.env.BASE_URL}brand/anomaly-nav/anomaly-brand-menu.js`
brandMenu.dataset.manifest = "brand-menu-hex.json"
document.head.append(brandMenu)
