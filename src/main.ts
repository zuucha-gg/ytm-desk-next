import './desk.css';
import { applyTheme, initialTheme } from './themes';
import { mount } from 'svelte';
import App from './routes/+page.svelte';

applyTheme(initialTheme());
mount(App, { target: document.getElementById('app')! });

