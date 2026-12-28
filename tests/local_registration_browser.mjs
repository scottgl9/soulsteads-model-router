import { pathToFileURL } from 'node:url';
import { strict as assert } from 'node:assert';
const { chromium } = await import(pathToFileURL(process.env.SOULSTEADS_PLAYWRIGHT_MODULE).href);
const browser = await chromium.launch({headless:true, executablePath:process.env.SOULSTEADS_CHROMIUM, args:['--no-sandbox']});
try {
 const page = await browser.newPage({viewport:{width:Number(process.argv[3]),height:800}});
 await page.goto(pathToFileURL(process.argv[2]).href);
 await page.getByRole('heading',{name:'Create the first owner account'}).waitFor();
 assert.equal(await page.getByLabel('One-time enrollment code').isVisible(),false);
 assert.equal(await page.getByLabel('Sign-in method').isVisible(),false);
 await page.getByLabel('Username',{exact:true}).fill('browser-owner');
 await page.getByLabel('Password',{exact:true}).fill('long browser fixture password');
 assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth),true);
 await page.getByRole('button',{name:'Create account'}).click();
 await page.getByRole('button',{name:'Sign out'}).waitFor({timeout:15000});
 await page.getByRole('button',{name:'Sign out'}).click();
 await page.getByRole('heading',{name:'Sign in'}).waitFor();
 console.log('PASS browser Router registration and sign-out at width '+process.argv[3]);
} finally { await browser.close(); }
