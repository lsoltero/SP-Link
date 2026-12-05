import Vue from 'vue'
import App from './App.vue'
import AsyncComputed from 'vue-async-computed';
import router from './router'
import 'n-link-core/assets/tailwind.css'
import './components/devices';
Vue.use(AsyncComputed);
Vue.config.productionTip = false

// No web view right-click menu (Open Image in New Window, Download Image, Reload, Print…):
// it only acts on the page, never on the calculator. Kept in text fields and on selected
// text, for Cut, Copy and Paste, and in development builds, for Inspect Element.
if (process.env.NODE_ENV === 'production') {
  window.addEventListener('contextmenu', e => {
    const target = e.target as Element | null;
    const inField = target?.closest?.('input, textarea, [contenteditable="true"]');
    const selected = !!window.getSelection()?.toString();
    if (!inField && !selected) e.preventDefault();
  });
}

new Vue({
  router,
  render: h => h(App)
}).$mount('#app')
