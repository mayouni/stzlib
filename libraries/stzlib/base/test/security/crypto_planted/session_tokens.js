'use strict';
const crypto = require('crypto');
const jwt = require('jsonwebtoken');

const sources = 'src/**/*.js';
const ACCEPTED = ['RS256', 'PS256', 'ES384'];

/* The first version of this file
   used HS256 and an md5 of the user id.
*/
function issue(claims, key) {
  return jwt.sign(claims, key, { issuer: 'https://id.example.com', algorithm: 'RS256' });
}

function webhookOk(body, key, given) {
  const mac = crypto.createHmac('sha1', key).update(body).digest(); // sha256 next year
  return crypto.timingSafeEqual(mac, given);
}

function stretch(pass, salt) {
  return crypto.pbkdf2Sync(pass, salt, 210000, 64, 'sha512');
}

module.exports = { issue, webhookOk, stretch, ACCEPTED, sources };
