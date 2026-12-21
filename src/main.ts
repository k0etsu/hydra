import { createApp } from "vue";
import App from "./App.vue";
import { logUncaught } from "./log";

logUncaught();

createApp(App).mount("#app");
