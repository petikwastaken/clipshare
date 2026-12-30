from flask import Blueprint, jsonify

import config

bp = Blueprint("health", __name__)


@bp.route("/health", methods=["GET"])
def health():
    try:
        with config.pool.connection() as c:
            c.execute("SELECT 1")
        config.s3_client.head_bucket(Bucket=config.S3_BUCKET)
        # The Windows client reads the website address and the name of the group from here.
        return jsonify({
            "status": "ok",
            "web": config.SPA_PAGE_URL,
            "name": config.INSTANCE_NAME,
        }), 200
    except Exception:
        return jsonify({"status": "error"}), 503
